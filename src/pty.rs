//! O pseudo-terminal onde um programa roda, e o acesso direto ao terminal de verdade.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, ExitStatus};

pub fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 }
}

/// Os ajustes do terminal de verdade. Tem que ser antes de a sessão mudar eles.
pub fn modes() -> io::Result<libc::termios> {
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

/// Muda o tamanho. O kernel avisa o programa.
pub fn resize(master: &File, cols: u16, rows: u16) {
    let size = winsize(cols, rows);
    // SAFETY: `size` é local e o fd está aberto.
    unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
}

/// Roda o comando num pseudo-terminal novo. Devolve o nosso lado dele e o número do processo.
pub fn spawn(cmd: &str, dir: &Path, cols: u16, rows: u16, modes: &libc::termios) -> io::Result<(File, i32)> {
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
    Ok((master, command.spawn()?.id() as i32))
}

pub fn send(pid: i32, signal: i32) {
    // SAFETY: `pid` é o grupo do nosso processo filho, que ainda não foi recolhido.
    unsafe { libc::kill(-pid, signal) };
}

pub enum State {
    Running,
    Stopped,
    Ended(ExitStatus),
}

pub fn state(pid: i32) -> State {
    let mut status = 0;
    // SAFETY: `status` é local; `pid` é nosso filho direto.
    let got = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG | libc::WUNTRACED) };
    match got {
        _ if got < 0 => State::Ended(ExitStatus::from_raw(0)),
        _ if got != pid => State::Running,
        _ if libc::WIFSTOPPED(status) => State::Stopped,
        _ => State::Ended(ExitStatus::from_raw(status)),
    }
}

/// O harness lê o Ctrl+Z como tecla? Senão, o próprio pseudo-terminal pausa quem estiver nele.
pub fn reads_ctrl_z(master: &File) -> bool {
    // SAFETY: `modes` é local e o fd está aberto.
    unsafe {
        let mut modes: libc::termios = std::mem::zeroed();
        libc::tcgetattr(master.as_raw_fd(), &mut modes) == 0 && modes.c_lflag & libc::ISIG == 0
    }
}

/// O programa edita a linha sozinho, como o bash e o zsh? Senão, quem edita é o pseudo-terminal.
pub fn edits_line(master: &File) -> bool {
    // SAFETY: `modes` é local e o fd está aberto.
    unsafe {
        let mut modes: libc::termios = std::mem::zeroed();
        libc::tcgetattr(master.as_raw_fd(), &mut modes) == 0 && modes.c_lflag & libc::ICANON == 0
    }
}

/// Tem algo rodando além do próprio `pid`? Num shell parado, quem usa o terminal é ele mesmo.
pub fn busy(master: &File, pid: i32) -> bool {
    // SAFETY: o fd está aberto.
    unsafe { libc::tcgetpgrp(master.as_raw_fd()) != pid }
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
/// roubar teclas do menu.
pub fn read_tty(buf: &mut [u8]) -> usize {
    // SAFETY: a leitura respeita o tamanho de `buf`.
    unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()).max(0) as usize }
}
