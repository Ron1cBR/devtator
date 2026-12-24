//! Linux: `openpty`, sinais e `poll`.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event};
pub use libc::{SIGCONT, SIGHUP, SIGKILL, SIGSTOP, SIGTERM};
use signal_hook::consts::{SIGCHLD, SIGWINCH};

use super::{Keyboard, Local, State, Woke};

/// Os ajustes do terminal.
pub type Modes = libc::termios;
/// O que esperar de um programa.
pub type Wait = libc::pollfd;
pub const NOTHING: Wait = libc::pollfd { fd: -1, events: 0, revents: 0 };

/// O shell do usuário.
pub const SHELL: &str = "exec \"${SHELL:-/bin/sh}\"";
/// O que apaga a palavra num shell: Alt+Backspace.
pub fn shell_erase_word() -> &'static [u8] {
    b"\x1b\x7f"
}
/// Quando a tela cresce, o pseudo-terminal redesenha o topo onde estava? Aqui ele não desenha nada.
pub const REDRAWS_TOP: bool = false;
/// O crossterm só entende as teclas comuns? Aqui ele entende também o protocolo novo de teclado.
pub const PLAIN_KEYS: bool = false;
/// O AltGr chega como Ctrl+Alt? Aqui chega só a letra que ele escreve.
pub const ALTGR_IS_CTRL_ALT: bool = false;
/// Quanto a saída de um programa pode demorar para chegar depois que ele terminou.
pub const LATE: Duration = Duration::ZERO;

// ---- o pseudo-terminal ----

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

/// Os ajustes do terminal de verdade. Tem que ser antes de a sessão mudar eles.
pub fn modes() -> io::Result<Modes> {
    // SAFETY: `modes` é local, e zeros são um valor válido para ele.
    unsafe {
        let mut modes: libc::termios = std::mem::zeroed();
        check(libc::tcgetattr(0, &mut modes))?;
        Ok(modes)
    }
}

/// Abre o par do pseudo-terminal, com os ajustes `modes`.
fn open(cols: u16, rows: u16, modes: &libc::termios) -> io::Result<(File, OwnedFd)> {
    let (mut master, mut slave) = (0, 0);
    let size = winsize(cols, rows);
    // SAFETY: os ponteiros apontam para variáveis locais válidas; os fds devolvidos são só nossos.
    unsafe {
        check(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), modes, &size))?;
        let pair = (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave));
        check(libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC))?;
        check(libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC))?;
        check(libc::fcntl(master, libc::F_SETFL, libc::O_NONBLOCK))?;
        Ok(pair)
    }
}

/// Um programa num pseudo-terminal: o nosso lado dele e o número do processo.
pub struct Program {
    master: File,
    pid: i32,
}

impl Program {
    /// Roda o comando num pseudo-terminal novo.
    pub fn open(cmd: &str, dir: &Path, (cols, rows): (u16, u16), modes: &Modes) -> io::Result<Self> {
        let (master, slave) = open(cols, rows, modes)?;
        let mut command = Command::new("sh");
        // comando simples: o programa toma o lugar do sh, um processo a menos na memória
        let simple = !cmd.contains(|c: char| ";&|<>(){}$`\n=".contains(c));
        let line = if simple { format!("exec {cmd}") } else { cmd.to_string() };
        command.arg("-c").arg(line).current_dir(dir).env("PWD", dir).env("DEVTATOR", env!("CARGO_PKG_VERSION"));
        command.stdin(slave.try_clone()?).stdout(slave.try_clone()?).stderr(slave);
        // SAFETY: só chamadas permitidas entre o fork e o exec.
        unsafe {
            command.pre_exec(|| {
                check(libc::setsid())?;
                check(libc::ioctl(0, libc::TIOCSCTTY, 0))?;
                Ok(())
            });
        }
        // quem espera por ele é o `state` abaixo, que também percebe quando ele é pausado
        Ok(Self { master, pid: command.spawn()?.id() as i32 })
    }

    /// Um programa que não existe, para os testes.
    #[cfg(test)]
    pub fn none() -> Self {
        Self { master: File::open("/dev/null").unwrap(), pid: 0 }
    }

    /// Muda o tamanho. O kernel avisa o programa.
    pub fn resize(&self, cols: u16, rows: u16) {
        let size = winsize(cols, rows);
        // SAFETY: `size` é local e o fd está aberto.
        unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
    }

    /// O que o loop espera: a saída do programa e, com `write`, a vez de mandar.
    pub fn waits(&self, write: bool) -> Wait {
        let write = if write { libc::POLLOUT } else { 0 };
        libc::pollfd { fd: self.master.as_raw_fd(), events: libc::POLLIN | write, revents: 0 }
    }

    pub fn signal(&self, signal: i32) {
        // SAFETY: `pid` é o grupo do nosso processo filho, que ainda não foi recolhido.
        unsafe { libc::kill(-self.pid, signal) };
    }

    pub fn state(&self) -> State {
        let mut status = 0;
        // SAFETY: `status` é local; `pid` é nosso filho direto.
        let got = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG | libc::WUNTRACED) };
        match got {
            _ if got < 0 => State::Ended(ExitStatus::from_raw(0)),
            _ if got != self.pid => State::Running,
            _ if libc::WIFSTOPPED(status) => State::Stopped,
            _ => State::Ended(ExitStatus::from_raw(status)),
        }
    }

    /// O harness lê o Ctrl+Z como tecla? Senão, o próprio pseudo-terminal pausa quem estiver nele.
    pub fn reads_ctrl_z(&self) -> bool {
        self.local_modes().is_some_and(|flags| flags & libc::ISIG == 0)
    }

    /// O programa edita a linha sozinho, como o bash e o zsh? Senão, quem edita é o pseudo-terminal.
    pub fn edits_line(&self) -> bool {
        self.local_modes().is_some_and(|flags| flags & libc::ICANON == 0)
    }

    fn local_modes(&self) -> Option<libc::tcflag_t> {
        // SAFETY: `modes` é local, zeros são um valor válido para ele, e o fd está aberto.
        unsafe {
            let mut modes: libc::termios = std::mem::zeroed();
            (libc::tcgetattr(self.master.as_raw_fd(), &mut modes) == 0).then_some(modes.c_lflag)
        }
    }

    /// Tem algo rodando além do próprio programa? Num shell parado, quem usa o terminal é ele mesmo.
    pub fn busy(&self) -> bool {
        // SAFETY: o fd está aberto.
        unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) != self.pid }
    }

    /// A pasta em que ele está agora.
    pub fn dir(&self) -> Option<PathBuf> {
        std::fs::read_link(format!("/proc/{}/cwd", self.pid)).ok()
    }
}

impl Read for Program {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.master.read(buf)
    }
}

impl Write for Program {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.master.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// O código de saída de um programa, como o shell conta.
pub fn code(status: ExitStatus) -> u8 {
    status.code().or(status.signal().map(|s| 128 + s)).unwrap_or(1) as u8
}

// ---- a espera ----

/// Avisa o loop, de outra thread, que há algo para ler.
pub struct Ringer(UnixStream);

impl Ringer {
    /// Devolve false se ninguém mais espera.
    pub fn ring(&mut self) -> bool {
        self.0.write_all(&[0]).is_ok()
    }
}

/// O outro lado do `Ringer`.
pub struct Bell(UnixStream);

impl Bell {
    /// Esquece os avisos que chegaram. Devolve true se não vem mais nenhum.
    pub fn clear(&mut self) -> bool {
        loop {
            match self.0.read(&mut [0; 16]) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }
}

pub fn bell() -> io::Result<(Bell, Ringer)> {
    let (bell, ringer) = UnixStream::pair()?;
    bell.set_nonblocking(true)?;
    Ok((Bell(bell), Ringer(ringer)))
}

/// Os avisos do sistema, pelos sinais.
pub struct Events {
    signals: UnixStream,
    /// Pedido de fora para fechar (SIGTERM ou janela fechada).
    killed: Arc<AtomicBool>,
    /// A janela mudou de tamanho desde a última olhada.
    winch: Arc<AtomicBool>,
}

impl Events {
    pub fn new() -> io::Result<Self> {
        let (signals, notify) = UnixStream::pair()?;
        signals.set_nonblocking(true)?;
        let killed = Arc::new(AtomicBool::new(false));
        for signal in [SIGTERM, SIGHUP] {
            signal_hook::flag::register(signal, killed.clone())?;
        }
        let winch = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register(SIGWINCH, winch.clone())?;
        for signal in [SIGCHLD, SIGWINCH, SIGTERM, SIGHUP] {
            signal_hook::low_level::pipe::register(signal, notify.try_clone()?)?;
        }
        Ok(Self { signals, killed, winch })
    }

    pub fn clear(&mut self) {
        while matches!(self.signals.read(&mut [0; 64]), Ok(n) if n > 0) {}
    }

    pub fn killed(&self) -> bool {
        self.killed.load(Ordering::Relaxed)
    }

    pub fn resized(&self) -> bool {
        self.winch.load(Ordering::Relaxed)
    }

    /// Antes de medir a janela: se ela mudar de novo, o aviso volta.
    pub fn measuring(&mut self) {
        self.winch.store(false, Ordering::Relaxed);
    }

    /// Espera teclas, um sinal, o diff ou os programas, por no máximo `limit`.
    pub fn wait(&mut self, limit: Option<Duration>, diff: Option<&Bell>, programs: &[Wait]) -> io::Result<Woke> {
        // arredonda para cima: acordar antes da hora só gastaria outra volta
        let ms = limit.map_or(-1, |t| t.as_micros().div_ceil(1000) as i32);
        let entry = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = vec![entry(0), entry(self.signals.as_raw_fd()), entry(diff.map_or(-1, |bell| bell.0.as_raw_fd()))];
        fds.extend(programs);
        // SAFETY: `fds` é um vetor local.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) } < 0 {
            let e = io::Error::last_os_error();
            let signal = Woke { signal: true, ..Woke::default() };
            return if e.kind() == io::ErrorKind::Interrupted { Ok(signal) } else { Err(e) };
        }
        // o terminal fechou: sair já. Os pseudo-terminais fecham junto e o kernel avisa quem estiver
        // neles (SIGHUP)
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err(io::Error::other("o terminal fechou"));
        }
        let ready = |fd: &libc::pollfd| fd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0;
        Ok(Woke {
            keys: ready(&fds[0]),
            signal: ready(&fds[1]),
            diff: ready(&fds[2]),
            programs: fds[3..].iter().map(|fd| (ready(fd), fd.revents & libc::POLLOUT != 0)).collect(),
        })
    }
}

// ---- o terminal de verdade ----

/// No Linux o terminal já vem pronto, e quem guarda e devolve o título é ele.
pub fn prepare() -> io::Result<()> {
    Ok(())
}

pub fn restore() {}

/// O próximo evento do crossterm.
pub fn read_event() -> io::Result<Event> {
    event::read()
}

/// Aqui não há o que esperar: o terminal não guarda o botão do mouse.
pub fn wait_release() {}

/// No Linux os bytes são sempre os mesmos, para o crossterm e para a sessão.
pub fn keyboard(_: Keyboard) {}

/// Pausa o devtator, junto com o grupo dele. Sem um shell para dar `fg`, o kernel ignora e nada trava.
pub fn pause() {
    // SAFETY: para o próprio grupo.
    unsafe { libc::kill(0, libc::SIGTSTP) };
}

pub fn write_out(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// Se o terminal de verdade fechou, daqui em diante a saída vai para o nada. Senão a primeira mensagem
/// de erro quebraria o devtator (o `eprintln!` não aceita falhar), em vez de ele sair.
pub fn mute_if_closed() {
    let mut tty = libc::pollfd { fd: 0, events: 0, revents: 0 };
    // SAFETY: `tty` é local, e os fds 1 e 2 continuam abertos, só que em outro arquivo.
    unsafe {
        if libc::poll(&mut tty, 1, 0) > 0 {
            if let Ok(null) = File::options().write(true).open("/dev/null") {
                libc::dup2(null.as_raw_fd(), 1);
                libc::dup2(null.as_raw_fd(), 2);
            }
        }
    }
}

/// Lê o que já chegou do teclado e do mouse. Direto do fd, sem o buffer do `io::stdin`, para não
/// roubar teclas do menu. None se o terminal fechou.
pub fn read_tty() -> Option<Vec<u8>> {
    let mut buf = [0; 1 << 14];
    // SAFETY: a leitura respeita o tamanho de `buf`.
    let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()).max(0) as usize };
    (n > 0).then(|| buf[..n].to_vec())
}

// ---- a área de transferência ----

/// Quanto esperar por um programa que não responde.
const WAIT: Duration = Duration::from_secs(1);
const X11: [&str; 3] = ["xclip", "-selection", "clipboard"];

/// Os comandos de copiar e de ler. None sem tela gráfica ou sem o programa instalado.
fn tools() -> Option<(&'static [&'static str], &'static [&'static str])> {
    let has = |var: &str| std::env::var_os(var).is_some_and(|v| !v.is_empty());
    if has("WAYLAND_DISPLAY") && crate::config::is_installed("wl-copy") {
        return Some((&["wl-copy"], &["wl-paste", "--no-newline"]));
    }
    (has("DISPLAY") && crate::config::is_installed("xclip"))
        .then_some((&X11, &["xclip", "-selection", "clipboard", "-o"]))
}

fn command(line: &[&str]) -> Command {
    let mut command = Command::new(line[0]);
    // grupo próprio: quem guarda o texto copiado continua vivo depois que a janela fecha
    command.args(&line[1..]).stderr(Stdio::null()).process_group(0);
    command
}

/// Recolhe o processo. Se ele não sair a tempo, é encerrado.
fn finish(mut child: Child, end: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Devolve false se não há quem copie.
pub fn copy(text: &str) -> bool {
    tools().is_some_and(|(copy, _)| {
        let Ok(mut child) = command(copy).stdin(Stdio::piped()).stdout(Stdio::null()).spawn() else { return false };
        let Some(mut stdin) = child.stdin.take() else { return false };
        // em outra thread: um programa que não lê prenderia a escrita
        let text = text.to_string();
        std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
        finish(child, Instant::now() + WAIT)
    })
}

pub fn can_paste() -> bool {
    tools().is_some()
}

pub fn paste() -> Option<String> {
    let (_, read) = tools()?;
    let mut child = command(read).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (done, wait) = channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = done.send(out);
    });
    let end = Instant::now() + WAIT;
    let out = wait.recv_timeout(WAIT).ok();
    let ok = finish(child, end);
    out.filter(|_| ok).map(|out| String::from_utf8_lossy(&out).into_owned())
}

// ---- arquivos, processos e hora ----

/// O programa que este caminho abre, se ele existe e é executável.
pub fn executable(path: &Path) -> Option<PathBuf> {
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then(|| path.to_path_buf())
}

/// Pasta existente, já resolvida.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

/// O caminho como o devtator escreve. No Linux só há um jeito.
pub fn usual(path: PathBuf) -> PathBuf {
    path
}

/// Pasta que o sistema esconde, além das que começam com `.`. None = nem deve aparecer.
pub fn hidden(_: &std::fs::DirEntry) -> Option<bool> {
    Some(false)
}

/// Quando o processo `pid` começou, do jeito que o Claude guarda. None se ele não está rodando.
pub fn started(pid: &str) -> Option<String> {
    let stat = std::fs::read_to_string(Path::new("/proc").join(pid).join("stat")).ok()?;
    stat.rsplit(')').next()?.split_whitespace().nth(19).map(str::to_string)
}

pub fn local_time(secs: i64) -> Local {
    // SAFETY: `tm` é local, e zeros são um valor válido para ele.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    Local {
        year: tm.tm_year as i64 + 1900,
        day_of_year: tm.tm_yday as i64,
        month: tm.tm_mon as u16 + 1,
        day: tm.tm_mday as u16,
        hour: tm.tm_hour as u16,
        minute: tm.tm_min as u16,
    }
}

/// O alocador guarda para si o que já foi liberado. Isto devolve ao sistema.
pub fn give_back() {
    // SAFETY: a chamada só mexe em memória já liberada.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programa_travado_nao_prende() {
        let start = Instant::now();
        let child = command(&["sleep", "30"]).spawn().unwrap();
        assert!(!finish(child, start + Duration::from_millis(50)));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
