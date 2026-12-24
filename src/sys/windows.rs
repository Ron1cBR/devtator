//! Windows: ConPTY, eventos do console e Win32.

use std::cell::Cell;
use std::ffi::OsStr;
use std::fs::DirEntry;
use std::io::{self, IsTerminal, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, MouseEventKind};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, SYSTEMTIME, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, GetShortPathNameW, SYNCHRONIZE,
};
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS, ENABLE_LINE_INPUT, ENABLE_MOUSE_INPUT,
    ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_QUICK_EDIT_MODE, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, GetConsoleMode, GetConsoleTitleW,
    GetNumberOfConsoleInputEvents, INPUT_RECORD, KEY_EVENT, LEFT_CTRL_PRESSED, RIGHT_CTRL_PRESSED,
    MOUSE_EVENT, MOUSE_EVENT_RECORD, PeekConsoleInputW, ReadConsoleInputW, SetConsoleCtrlHandler, WriteConsoleInputW,
    SetConsoleMode, SetConsoleTitleW, WINDOW_BUFFER_SIZE_EVENT,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_MENU, VkKeyScanW};

use super::conpty::{self, ENDED, Launch, Output, wake, wake_event};
use super::{Keyboard, Local, State, Woke};
use crate::config;

/// Os sinais do Linux que têm um parecido aqui: os dois primeiros fecham o pseudo-terminal, como a
/// janela que fecha, e o terceiro encerra na hora. Pausar não existe.
pub const SIGTERM: i32 = 15;
pub const SIGHUP: i32 = 1;
pub const SIGKILL: i32 = 9;
pub const SIGSTOP: i32 = 19;
pub const SIGCONT: i32 = 18;

/// Aqui os ajustes do terminal são de cada pseudo-terminal, e não passam de um para o outro.
pub struct Modes;
/// O que esperar de um programa.
pub type Wait = Option<Arc<Output>>;
pub const NOTHING: Wait = None;

/// O shell do usuário: vazio, porque quem monta a linha é o `shell`.
pub const SHELL: &str = "";
/// O que apaga a palavra num shell: Ctrl+Backspace, que o PowerShell e o cmd já entendem. No bash, Alt+Backspace.
pub fn shell_erase_word() -> &'static [u8] {
    let name = shell().0.file_stem().unwrap_or_default().to_ascii_lowercase();
    if ["cmd", "pwsh", "powershell"].iter().any(|own| name == *own) { b"\x08" } else { b"\x1b\x7f" }
}
/// Quando a tela cresce, o pseudo-terminal redesenha o topo onde estava? O ConPTY não conhece o histórico.
pub const REDRAWS_TOP: bool = true;
/// O crossterm só entende as teclas comuns? Com o protocolo novo de teclado, que o Claude liga, o Esc
/// chega como `ESC [ 27 u`, e aqui ele não lê sequências.
pub const PLAIN_KEYS: bool = true;
/// O AltGr chega como Ctrl+Alt.
pub const ALTGR_IS_CTRL_ALT: bool = true;
/// Quanto a saída de um programa pode demorar para chegar depois que ele terminou.
pub const LATE: Duration = Duration::from_secs(1);

pub fn modes() -> io::Result<Modes> {
    Ok(Modes)
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn narrow(text: &[u16]) -> PathBuf {
    std::ffi::OsString::from_wide(text).into()
}

// ---- os programas ----

/// Um programa num pseudo-terminal.
pub struct Program(Option<conpty::Program>);

impl Program {
    /// Roda o comando num pseudo-terminal novo.
    pub fn open(cmd: &str, dir: &Path, (cols, rows): (u16, u16), _: &Modes) -> io::Result<Self> {
        let (program, line) = if cmd == SHELL { shell() } else { command_line(cmd) };
        let cmd_exe = program.as_os_str().eq_ignore_ascii_case(system("cmd.exe"));
        if cmd_exe && dir.to_string_lossy().starts_with(r"\\") {
            // ele abriria em `C:\Windows`, sem avisar, e a IA trabalharia lá
            return Err(io::Error::other(r"o cmd não abre pasta de rede (\\...). Ligue ela a uma letra, como Z:, no Explorer"));
        }
        let version = ("DEVTATOR", OsStr::new(env!("CARGO_PKG_VERSION")));
        // sem isto o cmd procura cada programa primeiro na pasta do projeto: o `node` que um `claude.cmd`
        // chama, ou o que vem depois de um `&&`. No shell do F4 vale o costume da pessoa
        let safe = ("NoDefaultCurrentDirectoryInExePath", OsStr::new("1"));
        let env = [version, safe];
        let env = if cmd_exe && cmd != SHELL { &env[..] } else { &env[..1] };
        let launch = Launch { program: Some(&program), line: line.as_ref(), dir, env };
        conpty::Program::open(&launch, cols, rows).map(|program| Self(Some(program)))
    }

    /// Um programa que não existe, para os testes.
    #[cfg(test)]
    pub fn none() -> Self {
        Self(None)
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        self.0.iter().for_each(|p| p.resize(cols, rows));
    }

    /// O que o loop espera. Escrever nunca espera: quem manda as teclas é outra thread.
    pub fn waits(&self, _: bool) -> Wait {
        self.0.as_ref().map(conpty::Program::output)
    }

    pub fn signal(&self, signal: i32) {
        let Some(program) = &self.0 else { return };
        match signal {
            SIGTERM | SIGHUP => program.hang_up(),
            SIGKILL => program.kill(),
            _ => {}
        }
    }

    pub fn state(&self) -> State {
        let Some(program) = &self.0 else { return State::Running };
        match program.exit_status() {
            Some(status) => {
                program.hang_up(); // o ConPTY só manda o resto da saída quando fecha
                State::Ended(status)
            }
            None => State::Running,
        }
    }

    /// Aqui o Ctrl+Z é uma tecla como as outras: não há o que pausar.
    pub fn reads_ctrl_z(&self) -> bool {
        false
    }

    /// Não dá para perguntar ao ConPTY. Os programas daqui editam a linha sozinhos.
    pub fn edits_line(&self) -> bool {
        true
    }

    /// Tem algo rodando além do próprio programa?
    pub fn busy(&self) -> bool {
        self.0.as_ref().is_some_and(|p| p.processes() > 1)
    }

    pub fn dir(&self) -> Option<PathBuf> {
        self.0.as_ref()?.dir()
    }
}

impl Read for Program {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.as_mut().map_or(Ok(0), |p| p.read(buf))
    }
}

impl Write for Program {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.as_mut().map_or(Ok(0), |p| p.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// O código de saída de um programa. O Windows usa números maiores que os do shell.
pub fn code(status: ExitStatus) -> u8 {
    status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1)
}

/// O programa e a linha de comando inteira. Um `.exe` abre direto, um processo a menos na memória. Um
/// `.cmd`, como os do npm, e um comando com `|` ou `&&` precisam do cmd.
///
/// O programa vai sempre com o caminho inteiro: o cmd procuraria primeiro na pasta do projeto, e um
/// `claude.cmd` dentro de um repositório baixado rodaria no lugar do verdadeiro.
fn command_line(cmd: &str) -> (PathBuf, String) {
    let cmd = cmd.trim();
    let name = config::program(cmd).unwrap_or(cmd);
    let end = cmd.find(name).map_or(0, |at| at + name.len());
    let args = cmd[end..].strip_prefix('"').unwrap_or(&cmd[end..]);
    let found = config::find(name).filter(|_| cmd.trim_start_matches('"').starts_with(name));
    let line = match &found {
        Some(path) => format!("\"{}\"{args}", path.display()),
        None => cmd.to_string(),
    };
    let simple = !cmd.contains(|c: char| "&|<>()^%\n".contains(c));
    match found {
        Some(path) if simple && is_exe(&path) => (path, line),
        _ => {
            let shell = system("cmd.exe");
            let line = format!("\"{}\" /d /s /c \"{line}\"", shell.display());
            (shell, line)
        }
    }
}

fn is_exe(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("com"))
}

/// Um programa do próprio Windows, sem passar pelo PATH.
fn system(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join("System32").join(name)
}

/// O PowerShell não muda a pasta do processo dele no `cd`. Sem isto, dividir o terminal abriria o novo
/// na pasta do projeto. O prompt da pessoa continua o dela, e roda primeiro para ver o `$?` certo.
const FOLLOW_CD: &str = "$global:DevtatorPrompt = $function:prompt; function global:prompt { & $global:DevtatorPrompt; \
                         try { [Environment]::CurrentDirectory = (Get-Location -PSProvider FileSystem).ProviderPath } catch {} }";

/// O shell da pessoa: o `SHELL`, que o Git Bash define (vale o caminho inteiro ou só o nome), o PowerShell
/// novo, o que vem com o Windows ou o cmd.
fn shell() -> (PathBuf, String) {
    let clear = |p: &String| Path::new(p).is_absolute() || !p.contains(std::path::is_separator);
    let own = std::env::var("SHELL").ok().filter(clear).and_then(|p| config::find(&p));
    let path = own
        .filter(|path| is_exe(path))
        .map(real_bash)
        .or_else(|| config::find("pwsh"))
        .or_else(|| config::find("powershell"))
        .unwrap_or_else(|| system("cmd.exe"));
    let name = path.file_stem().unwrap_or_default().to_ascii_lowercase();
    let args = if name == "pwsh" || name == "powershell" {
        format!(" -NoLogo -NoExit -Command \"{FOLLOW_CD}\"")
    } else {
        String::new()
    };
    let line = format!("\"{}\"{args}", path.display());
    (path, line)
}

/// O `Git\bin\bash.exe` só abre o `Git\usr\bin\bash.exe` e fica esperando: a pasta e os processos que
/// interessam são os do segundo.
fn real_bash(path: PathBuf) -> PathBuf {
    let real = path.parent().and_then(Path::parent).map(|git| git.join(r"usr\bin\bash.exe"));
    let wrapper = path.ends_with(r"bin\bash.exe") && !path.ends_with(r"usr\bin\bash.exe");
    real.filter(|real| wrapper && real.is_file()).unwrap_or(path)
}

// ---- a espera ----

#[derive(Default)]
struct Rung {
    rung: AtomicBool,
    /// Um dos lados saiu.
    alone: AtomicBool,
}

/// Avisa o loop, de outra thread, que há algo para ler.
pub struct Ringer(Arc<Rung>);

impl Ringer {
    /// Devolve false se ninguém mais espera.
    pub fn ring(&mut self) -> bool {
        self.0.rung.store(true, Ordering::Release);
        wake();
        !self.0.alone.load(Ordering::Acquire)
    }
}

impl Drop for Ringer {
    fn drop(&mut self) {
        self.0.alone.store(true, Ordering::Release);
        self.ring();
    }
}

/// O outro lado do `Ringer`.
pub struct Bell(Arc<Rung>);

impl Bell {
    /// Esquece os avisos que chegaram. Devolve true se não vem mais nenhum.
    pub fn clear(&mut self) -> bool {
        self.0.rung.store(false, Ordering::Release);
        self.0.alone.load(Ordering::Acquire)
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.0.alone.store(true, Ordering::Release);
    }
}

pub fn bell() -> io::Result<(Bell, Ringer)> {
    let rung = Arc::new(Rung::default());
    Ok((Bell(rung.clone()), Ringer(rung)))
}

/// O Windows avisou que a janela mudou de tamanho. O aviso vem junto com as teclas.
static RESIZED: AtomicBool = AtomicBool::new(false);

/// Os avisos do sistema: um programa que terminou e o tamanho da janela. Quando a janela fecha não há
/// o que fazer: o Windows encerra o devtator, os pseudo-terminais fecham junto e quem está neles é avisado.
pub struct Events {
    size: (u16, u16),
    /// Quando o tamanho foi conferido, o que deu, e se a última pergunta ficou sem conferir.
    looked: Cell<Instant>,
    changed: Cell<bool>,
    skipped: Cell<bool>,
}

/// Conferir o tamanho é uma conversa com o console. A cada volta do loop, com um programa escrevendo
/// sem parar, ela gastaria mais do que todo o resto.
const LOOK: Duration = Duration::from_millis(50);

impl Events {
    pub fn new() -> io::Result<Self> {
        let looked = Cell::new(Instant::now());
        Ok(Self { size: size(), looked, changed: Cell::new(false), skipped: Cell::new(false) })
    }

    pub fn clear(&mut self) {
        ENDED.store(false, Ordering::Release);
    }

    pub fn killed(&self) -> bool {
        false
    }

    pub fn resized(&self) -> bool {
        let recent = self.looked.get().elapsed() < LOOK;
        self.skipped.set(recent);
        if !recent {
            self.looked.set(Instant::now());
            self.changed.set(self.size != size());
        }
        RESIZED.load(Ordering::Relaxed) || self.changed.get()
    }

    pub fn measuring(&mut self) {
        RESIZED.store(false, Ordering::Relaxed); // antes de medir: se mudar de novo, o aviso volta
        self.size = size();
        self.changed.set(false);
    }

    /// Espera teclas, o fim de um programa, o diff ou a saída dos programas, por no máximo `limit`.
    pub fn wait(&mut self, limit: Option<Duration>, diff: Option<&Bell>, programs: &[Wait]) -> io::Result<Woke> {
        let look = |keys| Woke {
            keys,
            signal: ENDED.load(Ordering::Acquire) || self.resized(),
            diff: diff.is_some_and(|bell| bell.0.rung.load(Ordering::Acquire)),
            programs: programs.iter().map(|p| (p.as_ref().is_some_and(|out| out.ready()), false)).collect(),
        };
        let now = look(false);
        // antes de dormir sem prazo o tamanho tem que ter sido conferido
        let limit = if self.skipped.get() { Some(limit.map_or(LOOK, |limit| limit.min(LOOK))) } else { limit };
        let ms = match limit {
            _ if now.signal || now.diff || now.programs.iter().any(|p| p.0) => 0,
            // arredonda para cima: acordar antes da hora só gastaria outra volta
            Some(limit) => limit.as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32,
            None => u32::MAX,
        };
        let handles = [stdin(), wake_event()];
        // SAFETY: os dois handles valem até o fim do processo.
        match unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, ms) } {
            WAIT_FAILED => Err(io::Error::other("o terminal fechou")),
            // o teclado é o primeiro da lista: se ele tem algo, é ele que volta
            first => Ok(look(first == WAIT_OBJECT_0)),
        }
    }
}

fn size() -> (u16, u16) {
    ratatui::crossterm::terminal::size().unwrap_or_default()
}

// ---- o terminal de verdade ----

fn stdin() -> HANDLE {
    io::stdin().as_raw_handle()
}

fn stdout() -> HANDLE {
    io::stdout().as_raw_handle()
}

fn mode(handle: HANDLE) -> Option<u32> {
    let mut mode = 0;
    // SAFETY: `mode` é local.
    (unsafe { GetConsoleMode(handle, &mut mode) } != 0).then_some(mode)
}

fn set_mode(handle: HANDLE, mode: u32) {
    // SAFETY: só muda ajustes do console. Um handle que não vale só faz a chamada falhar.
    unsafe { SetConsoleMode(handle, mode) };
}

/// Como o console estava ao abrir: a entrada, a saída e o título.
static BEFORE: OnceLock<(u32, u32, Vec<u16>)> = OnceLock::new();
/// O último ajuste da entrada: repetir o mesmo seria uma conversa à toa com o console.
static INPUT: AtomicU32 = AtomicU32::new(u32::MAX);

/// Ctrl+Break encerraria o devtator sem devolver o terminal.
unsafe extern "system" fn on_break(event: u32) -> i32 {
    (event == CTRL_BREAK_EVENT) as i32
}

/// Guarda como o console estava, e liga nele as sequências de cor e de cursor.
pub fn prepare() -> io::Result<()> {
    let (Some(input), Some(output)) = (mode(stdin()), mode(stdout())) else {
        // o terminal do Git Bash (mintty) parece um, mas para o Windows é só um canal
        let mintty = io::stdin().is_terminal();
        return Err(io::Error::other(match mintty {
            true => "este terminal não é um console do Windows. Abra pelo Windows Terminal, ou com: winpty devtator",
            false => "devtator precisa rodar num terminal",
        }));
    };
    let mut title = vec![0; 1 << 10];
    // SAFETY: o tamanho é o do vetor, e `on_break` não usa nada de fora.
    unsafe {
        let n = GetConsoleTitleW(title.as_mut_ptr(), title.len() as u32) as usize;
        title.truncate(n.min(title.len() - 1));
        SetConsoleCtrlHandler(Some(on_break), 1);
    }
    title.push(0);
    let _ = BEFORE.set((input, output, title));
    set_mode(stdout(), output | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    if mode(stdout()).is_none_or(|now| now & ENABLE_VIRTUAL_TERMINAL_PROCESSING == 0) {
        return Err(io::Error::other("este console é antigo demais: precisa do Windows 10 1809 ou mais novo"));
    }
    Ok(())
}

/// Devolve o console como estava.
pub fn restore() {
    if let Some((input, output, title)) = BEFORE.get() {
        // SAFETY: o título termina em zero.
        unsafe { SetConsoleTitleW(title.as_ptr()) };
        set_mode(stdin(), *input | ENABLE_EXTENDED_FLAGS);
        set_mode(stdout(), *output);
        INPUT.store(u32::MAX, Ordering::Relaxed);
    }
}

/// O crossterm lê as teclas como eventos. A sessão quer os bytes que um terminal do Linux mandaria.
pub fn keyboard(who: Keyboard) {
    let before = BEFORE.get().map_or(0, |b| b.0) & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT);
    let base = before & !ENABLE_VIRTUAL_TERMINAL_INPUT | ENABLE_EXTENDED_FLAGS | ENABLE_WINDOW_INPUT;
    let mouse = base & !ENABLE_QUICK_EDIT_MODE | ENABLE_MOUSE_INPUT;
    let wanted = match who {
        Keyboard::Keys => base,
        Keyboard::Mouse => mouse,
        Keyboard::Bytes => mouse | ENABLE_VIRTUAL_TERMINAL_INPUT,
    };
    if INPUT.load(Ordering::Relaxed) != wanted {
        if who == Keyboard::Bytes {
            wait_release();
        }
        INPUT.store(wanted, Ordering::Relaxed);
        set_mode(stdin(), wanted);
        if wanted == mouse {
            // quem soltou o botão do último clique pode ter sido a sessão, e o crossterm não veria o próximo
            let mut free = INPUT_RECORD { EventType: MOUSE_EVENT as u16, ..Default::default() };
            free.Event.MouseEvent = MOUSE_EVENT_RECORD::default();
            // SAFETY: um registro inteiro, com nenhum botão apertado.
            unsafe { WriteConsoleInputW(stdin(), &free, 1, &mut 0) };
        }
    }
}

/// O botão do mouse está apertado, até onde as telas viram.
static HELD: AtomicBool = AtomicBool::new(false);

/// O próximo evento do crossterm.
pub fn read_event() -> io::Result<Event> {
    let event = event::read()?;
    if let Event::Mouse(mouse) = &event {
        match mouse.kind {
            MouseEventKind::Down(_) => HELD.store(true, Ordering::Relaxed),
            MouseEventKind::Up(_) | MouseEventKind::Moved => HELD.store(false, Ordering::Relaxed),
            _ => {}
        }
    }
    Ok(event)
}

/// Espera o botão do mouse soltar, sem tirar nada da fila. Na sessão o console só repassa os bytes do
/// mouse: ele acharia que o botão continua apertado, e o próximo clique num menu não valeria.
pub fn wait_release() {
    let start = Instant::now();
    while HELD.load(Ordering::Relaxed) && start.elapsed() < Duration::from_millis(400) {
        let mut n = 0;
        // SAFETY: zeros são um valor válido, e a leitura respeita o tamanho do vetor. O tipo diz qual
        // parte do registro vale.
        let free = unsafe {
            let mut records: [INPUT_RECORD; 256] = std::mem::zeroed();
            PeekConsoleInputW(stdin(), records.as_mut_ptr(), records.len() as u32, &mut n);
            let mut mouse = records[..n as usize].iter().filter(|r| r.EventType == MOUSE_EVENT as u16);
            mouse.any(|r| r.Event.MouseEvent.dwButtonState & 0x1f == 0)
        };
        if free {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    HELD.store(false, Ordering::Relaxed);
}

pub fn pause() {}

/// O console só aceita texto inteiro, e a saída de um programa pode ter qualquer coisa.
pub fn write_out(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(String::from_utf8_lossy(bytes).as_bytes())?;
    out.flush()
}

pub fn mute_if_closed() {}

/// Lê o que já chegou do teclado e do mouse, como bytes. Vazio se só vieram avisos que não são
/// teclas. None se o terminal fechou.
pub fn read_tty() -> Option<Vec<u8>> {
    /// A primeira metade de uma letra que o Windows manda em duas.
    static HALF: AtomicU16 = AtomicU16::new(0);
    let mut units = Vec::new();
    match HALF.swap(0, Ordering::Relaxed) {
        0 => {}
        half => units.push(half),
    }
    // SAFETY: zeros são um valor válido, e a leitura respeita o tamanho do vetor.
    unsafe {
        let mut records: [INPUT_RECORD; 256] = std::mem::zeroed();
        let mut waiting = 0;
        while GetNumberOfConsoleInputEvents(stdin(), &mut waiting) != 0 {
            if waiting == 0 || units.len() > 1 << 14 {
                break;
            }
            let mut n = 0;
            if ReadConsoleInputW(stdin(), records.as_mut_ptr(), records.len() as u32, &mut n) == 0 {
                return None;
            }
            for record in &records[..n as usize] {
                if record.EventType == WINDOW_BUFFER_SIZE_EVENT as u16 {
                    RESIZED.store(true, Ordering::Relaxed);
                }
                if record.EventType != KEY_EVENT as u16 {
                    continue;
                }
                let key = record.Event.KeyEvent;
                let (code, unit) = (key.wVirtualKeyCode, key.uChar.UnicodeChar);
                // Alt + números: a letra só vem quando o Alt solta
                let alt_code = key.bKeyDown == 0 && code == VK_MENU && unit != 0;
                // o Ctrl+Espaço é o zero, e chega como a tecla que faria um zero neste teclado
                let ctrl = key.dwControlKeyState & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED) != 0;
                let nul = code == 0 || ctrl && code == VkKeyScanW(0) as u16 & 0xff;
                if alt_code || key.bKeyDown != 0 && (unit != 0 || nul) {
                    units.extend(std::iter::repeat_n(unit, key.wRepeatCount.max(1) as usize));
                }
            }
        }
    }
    if let Some(half) = units.pop_if(|last| (0xd800..0xdc00).contains(last)) {
        HALF.store(half, Ordering::Relaxed);
    }
    Some(String::from_utf16_lossy(&units).into_bytes())
}

// ---- a área de transferência ----

/// A área de transferência é de um programa por vez: se outro está com ela, tenta mais um pouco.
struct Clipboard;

impl Clipboard {
    fn open() -> Option<Self> {
        for _ in 0..20 {
            // SAFETY: sem janela, ela fica com este processo até o `drop`.
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Some(Self);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: foi aberta em `open`.
        unsafe { CloseClipboard() };
    }
}

/// Por SSH a área de transferência daqui não é a de quem está na frente da tela.
fn remote() -> bool {
    std::env::var_os("SSH_CONNECTION").is_some_and(|v| !v.is_empty())
}

/// Devolve false se não deu para copiar.
pub fn copy(text: &str) -> bool {
    if remote() {
        return false;
    }
    let text: Vec<u16> = text.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    let Some(_open) = Clipboard::open() else { return false };
    // SAFETY: a memória tem o tamanho do texto. Se o Windows aceita, ela passa a ser dele.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&text[..]));
        let to = GlobalLock(memory);
        if to.is_null() {
            return false;
        }
        to.cast::<u16>().copy_from_nonoverlapping(text.as_ptr(), text.len());
        GlobalUnlock(memory);
        EmptyClipboard();
        !SetClipboardData(CF_UNICODETEXT as u32, memory).is_null()
    }
}

pub fn can_paste() -> bool {
    // SAFETY: só pergunta.
    !remote() && unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT as u32) != 0 }
}

pub fn paste() -> Option<String> {
    let _open = Clipboard::open()?;
    // SAFETY: a memória é do Windows e vale enquanto a área está aberta. A leitura para no zero ou no
    // fim dela.
    unsafe {
        let memory = GetClipboardData(CF_UNICODETEXT as u32);
        let from = GlobalLock(memory).cast::<u16>();
        if from.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(from, GlobalSize(memory) / 2);
        let text = String::from_utf16_lossy(all.split(|unit| *unit == 0).next().unwrap_or_default());
        GlobalUnlock(memory);
        Some(text)
    }
}

// ---- arquivos, processos e hora ----

/// O programa que este caminho abre, com a extensão se ela faltar.
pub fn executable(path: &Path) -> Option<PathBuf> {
    const KINDS: [&str; 4] = ["exe", "com", "cmd", "bat"];
    // sem seguir o link: os da loja da Microsoft só o Windows sabe abrir
    let exists = |path: &Path| path.symlink_metadata().is_ok_and(|m| !m.is_dir());
    if path.extension().is_some_and(|e| KINDS.iter().any(|kind| e.eq_ignore_ascii_case(kind))) {
        return exists(path).then(|| path.to_path_buf());
    }
    KINDS.iter().map(|kind| PathBuf::from(format!("{}.{kind}", path.display()))).find(|path| exists(path))
}

/// Pasta existente, já resolvida, na forma que os programas entendem: `C:\pasta`, e não `\\?\C:\pasta`.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    // `C:` sozinho seria a pasta em que o devtator abriu
    let drive = path.as_os_str().len() == 2 && path.to_string_lossy().ends_with(':');
    let path = &if drive { PathBuf::from(format!(r"{}\", path.display())) } else { path.into() };
    let real = std::fs::canonicalize(path)?;
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with(r"UNC\") => Ok(rest.into()),
        // na rede vale o caminho como foi escrito: o cmd só entende a letra da unidade
        _ => Ok(std::path::absolute(path)?.components().collect()),
    }
}

/// O caminho com as maiúsculas do disco, como o `resolve` devolve: o `cd c:\users` do PowerShell e o VS Code
/// deixam como a pessoa escreveu.
pub fn usual(path: PathBuf) -> PathBuf {
    let same = |real: &PathBuf| real.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
    if let Some(real) = resolve(&path).ok().filter(same) {
        return real;
    }
    match path.to_str() {
        Some(text) if text.as_bytes().get(1) == Some(&b':') => (text[..1].to_ascii_uppercase() + &text[1..]).into(),
        _ => path,
    }
}

/// Pasta que o Windows esconde. None = nem o Explorer mostra: a lixeira e os atalhos antigos, como
/// `Configurações Locais`, que só devolvem erro.
pub fn hidden(entry: &DirEntry) -> Option<bool> {
    let flags = entry.metadata().map_or(0, |m| m.file_attributes());
    let (hidden, system) = (flags & FILE_ATTRIBUTE_HIDDEN != 0, flags & FILE_ATTRIBUTE_SYSTEM != 0);
    (!(hidden && system)).then_some(hidden)
}

/// Quando o processo `pid` começou, do jeito que o Claude guarda. None se ele não está rodando.
pub fn started(pid: &str) -> Option<String> {
    let pid = pid.parse().ok()?;
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut start, mut end, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: o handle é só nosso, e os ponteiros são de variáveis locais.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return None;
        }
        let process = OwnedHandle::from_raw_handle(process);
        let handle = process.as_raw_handle();
        let running = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
        if !running || GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) == 0 {
            return None;
        }
    }
    Some(((start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64).to_string())
}

pub fn local_time(secs: i64) -> Local {
    // o Windows conta de 1601, em décimos de microssegundo
    let ticks = (secs + 11_644_473_600).max(0) as u64 * 10_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: zeros são um valor válido, e os ponteiros são de variáveis locais.
    let now = unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
        FileTimeToSystemTime(&file, &mut utc);
        SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local);
        local
    };
    let leap = now.wYear % 4 == 0 && (now.wYear % 100 != 0 || now.wYear % 400 == 0);
    let days = [31, 28 + leap as i64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let before: i64 = days.iter().take(now.wMonth.saturating_sub(1) as usize).sum();
    Local {
        year: now.wYear as i64,
        day_of_year: before + now.wDay as i64 - 1,
        month: now.wMonth,
        day: now.wDay,
        hour: now.wHour,
        minute: now.wMinute,
    }
}

/// O caminho curto (`C:\Users\JOAOSI~1`), sem espaços nem acentos. None se o disco não guarda um.
pub fn short(path: &str) -> Option<String> {
    let path = wide(path);
    let mut out = vec![0; 1 << 10];
    // SAFETY: o caminho termina em zero, e o tamanho é o do vetor.
    let n = unsafe { GetShortPathNameW(path.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
    (n > 0 && n < out.len()).then(|| narrow(&out[..n]).to_string_lossy().into_owned())
}

/// No Windows o alocador já devolve os pedaços grandes.
pub fn give_back() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_abre_direto_e_o_resto_pelo_cmd() {
        let tmp = std::env::temp_dir().join(format!("devtator-linha-{}", std::process::id()));
        let bin = tmp.join("com espaço");
        std::fs::create_dir_all(&bin).unwrap();
        for name in ["um.exe", "dois.cmd", "tres", "tres.cmd"] {
            std::fs::write(bin.join(name), "").unwrap();
        }
        let at = |name: &str| bin.join(name).display().to_string();
        let cmd = |line: &str| (system("cmd.exe"), format!("\"{}\" /d /s /c \"{line}\"", system("cmd.exe").display()));

        // com o caminho entre aspas
        let (program, line) = command_line(&format!("\"{}\" --yolo \"a b\"", at("um")));
        assert_eq!((program, line), (bin.join("um.exe"), format!("\"{}\" --yolo \"a b\"", at("um.exe"))));
        assert_eq!(command_line(&format!("\"{}\" chat", at("dois"))), cmd(&format!("\"{}\" chat", at("dois.cmd"))));
        // o npm deixa também um script do sh, sem extensão, que o Windows não abre
        assert_eq!(command_line(&format!("\"{}\"", at("tres"))), cmd(&format!("\"{}\"", at("tres.cmd"))));
        assert_eq!(command_line(&format!("\"{}\" | more", at("um"))), cmd(&format!("\"{}\" | more", at("um.exe"))));
        // pelo PATH, com o caminho inteiro
        assert_eq!(command_line("cmd /c ver").0, config::find("cmd").unwrap());
        assert_eq!(command_line("nao-existe-devtator --x"), cmd("nao-existe-devtator --x"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// Em pasta de rede o cmd abre em `C:\Windows` sem avisar.
    #[test]
    fn cmd_recusa_pasta_de_rede() {
        let open = |cmd: &str| Program::open(cmd, Path::new(r"\\localhost\C$"), (80, 24), &Modes);
        assert!(open("cmd /c exit").is_err_and(|e| e.to_string().contains("rede")));
        assert!(open("cmd /c exit | more").is_err_and(|e| e.to_string().contains("rede")));
    }

    #[test]
    fn bash_do_git_sem_o_intermediario() {
        let git = std::env::temp_dir().join(format!("devtator-bash-{}", std::process::id()));
        for dir in [r"bin", r"usr\bin"] {
            std::fs::create_dir_all(git.join(dir)).unwrap();
            std::fs::write(git.join(dir).join("bash.exe"), "").unwrap();
        }
        let real = git.join(r"usr\bin\bash.exe");
        assert_eq!((real_bash(git.join(r"bin\bash.exe")), real_bash(real.clone())), (real.clone(), real));
        assert_eq!(real_bash(r"C:\msys\bin\bash.exe".into()), Path::new(r"C:\msys\bin\bash.exe"));
        std::fs::remove_dir_all(&git).unwrap();
    }

    #[test]
    fn pastas_na_forma_comum() {
        let tmp = std::env::temp_dir().join(format!("devtator-forma-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("Projeto")).unwrap();
        let real = resolve(&tmp).unwrap();
        assert!(!real.to_string_lossy().starts_with(r"\\"), "{real:?}");
        let typed = format!("{}/projeto/../PROJETO/", tmp.to_string_lossy().replace('\\', "/"));
        assert_eq!(resolve(Path::new(&typed)).unwrap().as_os_str(), real.join("Projeto").as_os_str());
        assert!(resolve(&tmp.join("nada")).is_err());
        assert_eq!(usual(r"c:\a\B".into()).as_os_str(), r"C:\a\B");
        assert_eq!(resolve(Path::new("c:")).unwrap().as_os_str(), r"C:\");
        let typed = real.join("Projeto").to_string_lossy().to_lowercase();
        assert_eq!(usual(typed.into()).as_os_str(), real.join("Projeto").as_os_str());
        assert_eq!(usual(r"\\pc\a".into()).as_os_str(), r"\\pc\a");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// Noutro processo, com uma área de transferência só dele: a sua continua com o que você copiou.
    #[test]
    fn copia_e_cola() {
        use windows_sys::Win32::System::StationsAndDesktops::{CreateWindowStationW, SetProcessWindowStation};
        const ALONE: &str = "DEVTATOR_COPIA_SOZINHO";
        if std::env::var_os(ALONE).is_none() {
            let mut test = std::process::Command::new(std::env::current_exe().unwrap());
            test.args(["--exact", "sys::windows::tests::copia_e_cola"]).env(ALONE, "1").env_remove("SSH_CONNECTION");
            let out = test.output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            return;
        }
        const ALL_ACCESS: u32 = 0x37f;
        // SAFETY: sem nome e sem ajustes. Vale até o fim deste processo.
        unsafe {
            let station = CreateWindowStationW(null(), 0, ALL_ACCESS, null());
            assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
            // o Windows pode devolver a da última vez, com o que ficou nela
            let _open = Clipboard::open().unwrap();
            assert_ne!(EmptyClipboard(), 0);
        }
        assert_eq!((can_paste(), paste()), (false, None));
        assert!(copy("ação 😀\nduas\r\nlinhas"));
        assert!(can_paste());
        assert_eq!(paste().unwrap(), "ação 😀\r\nduas\r\nlinhas");
        assert!(copy(""));
        assert_eq!(paste().unwrap(), "");
    }

    #[test]
    fn processo_rodando() {
        let me = started(&std::process::id().to_string()).unwrap();
        assert!(me.parse::<u64>().unwrap() > 130_000_000_000_000_000, "{me}"); // depois de 2012
        let mut child = std::process::Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
        child.wait().unwrap();
        assert_eq!(started(&child.id().to_string()), None); // terminou, mesmo com o handle aberto
        assert_eq!(started("lixo"), None);
    }

    #[test]
    fn dia_do_ano() {
        for (secs, year, day) in [(1_709_208_000, 2024, 59), (1_735_646_400, 2024, 365), (1_797_940_800, 2026, 355)] {
            let at = local_time(secs); // meio-dia em UTC, ou perto: o mesmo dia em quase todo fuso
            assert_eq!((at.year, at.day_of_year), (year, day));
        }
    }
}
