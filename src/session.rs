//! O harness aberto dentro do devtator.
//!
//! O harness roda num pseudo-terminal e desenha num emulador na memória. O devtator monta a tela:
//! o header em cima, o harness embaixo e, se você pedir, o git diff e um terminal ao lado. Só o que
//! mudou de um quadro para o outro vai para o terminal de verdade.

use std::io::{self, BufWriter, Read, Stdout, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::{Terminal, TerminalOptions, Viewport};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::crossterm::terminal;
use ratatui::layout::{Position, Rect};
use ratatui::prelude::CrosstermBackend;
use ratatui::style::{Color, Style};
use ratatui::text::Span;
use signal_hook::consts::{SIGCHLD, SIGHUP, SIGTERM, SIGWINCH};

use crate::diff::{self, Diff, Look, SIDE};
use crate::filter::set_mode;
use crate::letters::put;
use crate::menu::{Answer, Menu};
use crate::term::Term;
use crate::theme::{Theme, cut, mix};
use crate::{App, BLINK, config, projects, pty, usage};

/// As teclas do devtator nos terminais comuns, no console do Linux e no protocolo novo de teclado.
const F2: [&[u8]; 4] = [b"\x1bOQ", b"\x1b[12~", b"\x1b[[B", b"\x1b[Q"];
const F3: [&[u8]; 3] = [b"\x1bOR", b"\x1b[13~", b"\x1b[[C"];
const F4: [&[u8]; 4] = [b"\x1bOS", b"\x1b[14~", b"\x1b[[D", b"\x1b[S"];
const F5: [&[u8]; 2] = [b"\x1b[15~", b"\x1b[[E"];
const CTRL_Z: u8 = 0x1a;
/// O terminal de verdade ganhou e perdeu o foco.
const FOCUS_IN: &[u8] = b"\x1b[I";
const FOCUS_OUT: &[u8] = b"\x1b[O";
/// Guarda o título da janela e devolve ele ao sair.
pub const TITLE_SAVE: &str = "\x1b[22;2t";
pub const TITLE_BACK: &str = "\x1b[23;2t";
/// Mouse inteiro para o devtator, que repassa aos programas o que é deles.
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l";
/// O shell do usuário.
const SHELL: &str = "exec \"${SHELL:-/bin/sh}\"";

/// Abaixo disso o header some, para sobrar tela para o harness.
const MIN_ROWS: u16 = 8;
/// Terminal mais estreito que isso não divide: o que estiver aberto ocupa a tela toda.
const MIN_SPLIT: u16 = 76;
/// Com menos colunas, a etiqueta do projeto fica sem a pasta de cima.
const MIN_PARENT: u16 = 60;
/// Colunas mínimas de cada lado da divisão.
const MIN_HARNESS: u16 = 38;
const MIN_SIDE: u16 = 32;
/// Linhas mínimas do diff e do terminal quando os dois dividem o lado.
const MIN_DIFF_ROWS: u16 = 8;
const MIN_SHELL_ROWS: u16 = 3;
/// O lado abre na metade da tela, e a barra na metade do lado.
const HALF: f32 = 0.5;
/// Metade do comprimento do puxador da barra.
const GRIP: u16 = 5;

/// Intervalo mínimo entre dois quadros.
const FRAME: Duration = Duration::from_millis(8);
/// Quanto esperar por um quadro que um programa começou e não terminou.
const SYNC_WAIT: Duration = Duration::from_millis(100);
/// Arrastando a divisão, os programas são avisados do tamanho novo só de vez em quando: eles
/// redesenham tudo.
const RESIZE: Duration = Duration::from_millis(60);
/// Dois cliques na divisão ou na barra dentro deste tempo voltam à metade.
const DOUBLE: Duration = Duration::from_millis(400);
/// Quanto esperar o harness fechar sozinho depois do quit.
const QUIT_WAIT: Duration = Duration::from_secs(3);
/// Depois que algo escreve, quanto esperar para reler a branch.
const INFO_WAIT: Duration = Duration::from_secs(1);
/// Até quando uma resposta do terminal ainda é da última pergunta.
const REPLY_WAIT: Duration = Duration::from_secs(2);

/// O último pedaço de `label`: o nome do projeto, sem a pasta de cima.
fn split_label(label: &str) -> (&str, &str) {
    label.split_at(label.rfind('/').map_or(0, |i| i + 1))
}

/// Título da janela: `projeto · devtator`.
fn title(label: &str) -> String {
    format!("\x1b]2;{} · devtator\x07", split_label(label).1)
}

// ---- onde fica cada parte ----

/// Quem pode receber o teclado.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pane {
    Harness,
    Shell,
}

/// O que está aberto e como a tela está dividida.
#[derive(Clone, Copy)]
struct Open {
    /// Colunas de que o diff precisa, se está aberto.
    diff: Option<u16>,
    shell: bool,
    /// O teclado está no terminal.
    typing: bool,
    /// O terminal foi o último a ser aberto: sem espaço para os dois, é ele que aparece.
    shell_last: bool,
    /// Que parte da largura é do harness, e que parte da altura do lado é do diff. A barra em 0 ou
    /// em 1 está encostada na ponta.
    split: f32,
    bar: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Layout {
    header: bool,
    harness: Rect,
    /// Coluna da divisão.
    split: Option<u16>,
    diff: Option<Rect>,
    /// Linha entre o diff e o terminal.
    bar: Option<Rect>,
    shell: Option<Rect>,
}

impl Layout {
    /// Algo cobre o harness?
    fn covered(&self) -> bool {
        self.split.is_none() && (self.diff.is_some() || self.shell.is_some())
    }

    fn shows_diff(&self) -> bool {
        self.diff.is_some_and(|r| r.height > 0)
    }

    fn shows_shell(&self) -> bool {
        self.shell.is_some_and(|r| r.height > 0)
    }

    /// A área de um programa, se ela está à vista. O terminal tem uma coluna de margem.
    fn pane(&self, pane: Pane) -> Option<Rect> {
        match pane {
            Pane::Harness => (!self.covered()).then_some(self.harness),
            Pane::Shell => self.shell.filter(|r| r.height > 0 && r.width > 1).map(|r| Rect { x: r.x + 1, width: r.width - 1, ..r }),
        }
    }
}

/// Se o lado não couber junto com o harness, uma coisa por vez ocupa a tela toda.
fn layout((cols, rows): (u16, u16), open: Open) -> Layout {
    let header = rows >= MIN_ROWS;
    let top = header as u16;
    let body = Rect::new(0, top, cols, rows.saturating_sub(top));
    let mut at = Layout { header, harness: body, split: None, diff: None, bar: None, shell: None };
    if open.diff.is_none() && !open.shell {
        return at;
    }
    let min = open.diff.unwrap_or(MIN_SIDE);
    if cols < MIN_SPLIT.max(MIN_HARNESS + 1 + min) {
        match open.shell && open.typing {
            true => at.shell = Some(body),
            false => at.diff = open.diff.map(|_| body),
        }
        return at;
    }
    let w = ((cols as f32 * open.split).round() as u16).clamp(MIN_HARNESS, cols - 1 - min);
    let side = Rect { x: w + 1, width: cols - w - 1, ..body };
    at.harness.width = w;
    at.split = Some(w);
    if open.diff.is_none() {
        at.shell = Some(side);
    } else if !open.shell {
        at.diff = Some(side);
    } else if side.height < MIN_DIFF_ROWS + 1 + MIN_SHELL_ROWS {
        match open.typing || open.shell_last {
            true => at.shell = Some(side),
            false => at.diff = Some(side),
        }
    } else {
        let last = side.height - 1;
        let y = match open.bar {
            bar if bar <= 0.0 => 0,
            bar if bar >= 1.0 => last,
            bar => ((last as f32 * bar).round() as u16).clamp(MIN_DIFF_ROWS, last - MIN_SHELL_ROWS),
        };
        at.diff = Some(Rect { height: y, ..side });
        at.bar = Some(Rect { y: side.y + y, height: 1, ..side });
        at.shell = Some(Rect { y: side.y + y + 1, height: last - y, ..side });
    }
    at
}

/// Onde a barra fica quando é arrastada até a linha `y` de `height`: perto da ponta, encosta nela.
fn bar_at(y: u16, height: u16) -> f32 {
    let last = height.saturating_sub(1).max(1);
    match y {
        _ if y < MIN_DIFF_ROWS / 2 => 0.0,
        _ if y + MIN_SHELL_ROWS / 2 >= last => 1.0,
        _ => y as f32 / last as f32,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Button {
    Shell,
    Diff,
    Menu,
}

/// Os botões do header, da direita para a esquerda: (qual, nome, tecla, coluna, largura).
/// `running`: o terminal está escondido com algo rodando.
fn buttons(cols: u16, running: bool) -> [(Button, &'static str, &'static str, u16, u16); 3] {
    let mut end = cols.saturating_sub(1);
    let shell = if running { "● terminal" } else { "terminal" };
    [(Button::Menu, "menu", "F2"), (Button::Diff, "diff", "F3"), (Button::Shell, shell, "F4")].map(|(id, name, key)| {
        let key = if cols >= MIN_SPLIT { key } else { "" };
        let w = (name.chars().count() + 2 + if key.is_empty() { 0 } else { key.len() + 1 }) as u16;
        let x = end.saturating_sub(w);
        end = x.saturating_sub(1);
        (id, name, key, x, w)
    })
}

/// A etiqueta do projeto: a pasta de cima, o nome e a largura com as margens.
fn tag(label: &str, cols: u16, running: bool) -> (&str, String, u16) {
    let end = buttons(cols, running)[2].3;
    let (parent, name) = split_label(label);
    let width = |text: &str| Span::raw(text).width();
    let room = end.saturating_sub(3) as usize; // as duas margens e um espaço antes dos botões
    let parent = if cols < MIN_PARENT || width(label) > room { "" } else { parent };
    let name = cut(name, room);
    let w = width(parent) + width(&name);
    (parent, name, if w == 0 { 0 } else { w as u16 + 2 })
}

// ---- teclado e mouse ----

#[derive(Debug, PartialEq)]
enum Input {
    /// Vai como chegou para quem está com o teclado.
    Keys(Vec<u8>),
    /// Resposta do terminal: vai para quem perguntou.
    Reply(Vec<u8>),
    Menu,
    Diff,
    Shell,
    /// Trocar o teclado de lugar. A tecla vai junto: sem terminal aberto, ela é do harness.
    Swap(&'static [u8]),
    /// Código do botão, coluna e linha a partir de zero, e se soltou.
    Mouse(u16, u16, u16, bool),
}

/// Tamanho da resposta do terminal no começo de `b`. None = não é uma. Zero = chegou pela metade.
fn reply_len(b: &[u8]) -> Option<usize> {
    match b {
        [0x1b, b'[', first, ..] if matches!(first, b'?' | b'>' | b'0'..=b'9') => {
            let end = b[2..].iter().position(|c| (0x40..=0x7e).contains(c)).map(|i| i + 2);
            match (first, end) {
                (b'0'..=b'9', end) => end.filter(|end| b[*end] == b'n').map(|end| end + 1),
                (_, end) => Some(end.map_or(0, |end| end + 1)),
            }
        }
        [0x1b, b']' | b'P', ..] => {
            let end = (2..b.len()).find(|i| b[*i] == 0x07 || b[*i] == b'\\' && b[*i - 1] == 0x1b);
            Some(end.map_or(0, |end| end + 1))
        }
        _ => None,
    }
}

/// Separa o que é do devtator do que é dos programas. O que sobrar chegou pela metade.
/// `replies`: separa também as respostas do terminal, que são de quem está sem o teclado.
fn split_input(bytes: &[u8], replies: bool) -> (Vec<Input>, Vec<u8>) {
    let mut out: Vec<Input> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if let Some(args) = rest.strip_prefix(b"\x1b[<") {
            match args.iter().position(|b| !b.is_ascii_digit() && *b != b';') {
                None => return (out, rest.to_vec()),
                Some(end) if matches!(args[end], b'M' | b'm') => {
                    let text = String::from_utf8_lossy(&args[..end]);
                    let n: Vec<u16> = text.split(';').filter_map(|n| n.parse().ok()).collect();
                    if let [button, x, y] = n[..] {
                        out.push(Input::Mouse(button, x.saturating_sub(1), y.saturating_sub(1), args[end] == b'm'));
                    }
                    i += 3 + end + 1;
                    continue;
                }
                Some(_) => {}
            }
        }
        if replies {
            match reply_len(rest) {
                Some(0) => return (out, rest.to_vec()),
                Some(n) => {
                    out.push(Input::Reply(rest[..n].to_vec()));
                    i += n;
                    continue;
                }
                None => {}
            }
        }
        let starts = |keys: &[&'static [u8]]| keys.iter().copied().find(|k| rest.starts_with(k));
        let key = None
            .or_else(|| starts(&F2).map(|k| (Input::Menu, k)))
            .or_else(|| starts(&F3).map(|k| (Input::Diff, k)))
            .or_else(|| starts(&F4).map(|k| (Input::Shell, k)))
            .or_else(|| starts(&F5).map(|k| (Input::Swap(k), k)));
        if let Some((input, key)) = key {
            out.push(input);
            i += key.len();
        } else {
            match out.last_mut() {
                Some(Input::Keys(keys)) => keys.push(bytes[i]),
                _ => out.push(Input::Keys(vec![bytes[i]])),
            }
            i += 1;
        }
    }
    (out, Vec::new())
}

/// O que está embaixo do ponteiro.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    None,
    /// A etiqueta do projeto.
    Tag,
    Button(Button),
    Split,
    Bar,
    Diff,
    Pane(Pane),
}

/// Quem recebe o mouse enquanto o botão está apertado.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    None,
    Pane(Pane),
    Split,
    Bar,
    Scroll,
}

// ---- a sessão ----

type Screen = Terminal<CrosstermBackend<BufWriter<Stdout>>>;

struct OpenMenu {
    menu: Menu,
    eye: bool,
    blink: Instant,
}

struct Session<'a> {
    app: &'a mut App,
    /// Nome da pasta no header. Ex.: `cliente/loja`.
    label: String,
    dir: &'a Path,
    /// A cor do projeto, das 8 do tema.
    color: usize,
    branch: Option<String>,
    /// Quando reler a branch. None enquanto ninguém escreve nada.
    info_at: Option<Instant>,

    harness: Term,
    /// Só existe depois do primeiro F4. Escondido, continua rodando.
    shell: Option<Term>,
    shell_open: bool,
    shell_last: bool,
    /// O terminal está fora da vista com algo rodando. Vale o que foi desenhado por último.
    running: bool,
    /// Quem está com o teclado.
    typing: Pane,
    /// Quem fez a última pergunta ao terminal, e quando.
    asked: Option<(Pane, Instant)>,
    modes: libc::termios,

    signals: UnixStream,
    /// Pedido de fora para fechar (SIGTERM ou janela fechada).
    killed: Arc<AtomicBool>,
    /// A janela mudou de tamanho desde a última olhada.
    winch: Arc<AtomicBool>,
    /// Tamanho do terminal de verdade, e se o próximo quadro começa de uma tela limpa, com ele.
    size: (u16, u16),
    stale: bool,
    /// Um aviso de mouse ou uma resposta que chegou pela metade.
    partial: Vec<u8>,

    menu: Option<OpenMenu>,
    diff: Option<Diff>,
    split: f32,
    bar: f32,
    grab: Grab,
    hover: Spot,
    clicked: (Spot, Instant),

    /// Algo mudou e ainda não foi desenhado.
    dirty: bool,
    drawn: Instant,
    quitting: Option<Instant>,
}

/// Abre o harness em `dir` com o comando `cmd` e volta quando ele fecha, com o código de saída dele.
pub fn run(app: &mut App, dir: &Path, cmd: &str) -> io::Result<u8> {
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

    let size = terminal::size()?;
    let modes = pty::modes()?;
    let rows = size.1.saturating_sub((size.1 >= MIN_ROWS) as u16);
    let harness = Term::open(&usage::watch(cmd, dir), dir, (size.0, rows), &modes)?;
    let now = Instant::now();
    let long_ago = now.checked_sub(INFO_WAIT).unwrap_or(now);
    let mut session = Session {
        label: app.label(dir),
        app,
        dir,
        color: projects::color(dir),
        branch: config::git_branch(dir),
        info_at: None,
        harness,
        shell: None,
        shell_open: false,
        shell_last: false,
        running: false,
        typing: Pane::Harness,
        asked: None,
        modes,
        signals,
        killed,
        winch,
        size,
        stale: false,
        partial: Vec::new(),
        menu: None,
        diff: None,
        split: HALF,
        bar: HALF,
        grab: Grab::None,
        hover: Spot::None,
        clicked: (Spot::None, long_ago),
        dirty: true,
        drawn: long_ago,
        quitting: None,
    };
    session.enter()?;
    // tamanho fixo: quem muda é o `draw`. Senão o ratatui mediria a janela de novo no meio do quadro,
    // e o que o layout calculou com o tamanho de antes cairia fora da tela
    let viewport = Viewport::Fixed(Rect::new(0, 0, size.0, size.1));
    let backend = CrosstermBackend::new(BufWriter::with_capacity(1 << 16, io::stdout()));
    let result = Terminal::with_options(backend, TerminalOptions { viewport }).and_then(|mut out| session.run(&mut out));
    session.leave()?;
    // o que o harness deixou na tela normal fica no terminal depois de sair, com o histórico.
    // Ex.: a conversa do Codex, ou o erro de um comando que não abriu
    let rest = session.harness.rest();
    if !rest.is_empty() {
        pty::write_out(format!("{rest}\x1b[0m\n").as_bytes())?;
    }
    let status = result?;
    if session.quitting.is_some() {
        return Ok(0); // saiu pelo menu: o harness foi fechado de propósito
    }
    Ok(status.code().or(status.signal().map(|s| 128 + s)).unwrap_or(1) as u8)
}

impl Session<'_> {
    // ---- entrar e sair da tela ----

    fn enter(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        let mut out = format!("\x1b[?1049h\x1b[2J{MOUSE_ON}{}", title(&self.label)).into_bytes();
        out.extend(self.pane(self.typing).filter.apply());
        pty::write_out(&out)
    }

    /// Deixa o terminal como estava, inclusive o que um programa ligou e não teve tempo de desligar.
    fn leave(&mut self) -> io::Result<()> {
        let mut out = MOUSE_OFF.as_bytes().to_vec();
        out.extend(self.pane(self.typing).filter.undo());
        out.extend(b"\x1b>\x1b[0 q\x1b[0m\x1b[?25h\x1b[?1049l");
        let written = pty::write_out(&out);
        terminal::disable_raw_mode()?;
        written
    }

    // ---- os programas ----

    /// O programa daquele lado. Sem terminal aberto, é sempre o harness.
    fn pane(&self, pane: Pane) -> &Term {
        match (&self.shell, pane) {
            (Some(shell), Pane::Shell) => shell,
            _ => &self.harness,
        }
    }

    fn pane_mut(&mut self, pane: Pane) -> &mut Term {
        match (&mut self.shell, pane) {
            (Some(shell), Pane::Shell) => shell,
            _ => &mut self.harness,
        }
    }

    /// Passa o teclado para `pane`: desfaz no terminal os ajustes de um e refaz os do outro.
    fn focus(&mut self, pane: Pane) {
        if pane == self.typing {
            return;
        }
        let mut out = self.pane(self.typing).filter.undo();
        out.extend(self.pane(pane).filter.apply());
        drop(pty::write_out(&out)); // se o terminal fechou, o loop percebe
        for (pane, event) in [(self.typing, FOCUS_OUT), (pane, FOCUS_IN)] {
            let term = self.pane_mut(pane);
            if term.filter.wants_focus() {
                term.push(event);
                term.flush();
            }
        }
        (self.typing, self.dirty) = (pane, true);
    }

    fn read(&mut self, pane: Pane) -> bool {
        let shown = self.layout().pane(pane).is_some();
        let typing = self.typing == pane;
        let heard = self.pane_mut(pane).read(typing, FRAME);
        if heard.asked {
            self.asked = Some((pane, Instant::now()));
        }
        if heard.changed {
            self.dirty |= shown;
            self.info_at.get_or_insert(Instant::now() + INFO_WAIT);
            if let Some(diff) = &mut self.diff {
                diff.touched();
            }
        }
        // fora da vista, só o ponto do botão pode mudar
        self.dirty |= pane == Pane::Shell && !shown && self.running != self.pane(pane).busy();
        heard.changed
    }

    /// O resto da saída do harness, depois que ele terminou. No quit, espera os processos dele que
    /// ainda estiverem salvando.
    fn drain(&mut self) {
        loop {
            let changed = self.read(Pane::Harness);
            let wait = self.quitting.is_some_and(|t| t.elapsed() < QUIT_WAIT);
            if self.harness.closed || !changed && !wait {
                return;
            }
            if !changed {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    /// Ctrl+Z: pausa o harness e o devtator, e o shell volta. O `fg` continua daqui.
    fn suspend(&mut self) -> io::Result<()> {
        self.harness.signal(libc::SIGSTOP);
        self.leave()?;
        pty::write_out(TITLE_BACK.as_bytes())?;
        // SAFETY: para o próprio grupo. Sem um shell para dar `fg`, o kernel ignora e nada trava.
        unsafe { libc::kill(0, libc::SIGTSTP) };

        pty::write_out(TITLE_SAVE.as_bytes())?;
        self.enter()?;
        self.measure()?; // a janela pode ter mudado na pausa
        self.harness.signal(libc::SIGCONT);
        Ok(())
    }

    /// Lê o tamanho da janela e pede uma tela limpa.
    fn measure(&mut self) -> io::Result<()> {
        self.winch.store(false, Ordering::Relaxed); // antes de medir: se mudar de novo, o aviso volta
        (self.size, self.stale, self.dirty) = (terminal::size()?, true, true);
        Ok(())
    }

    fn quit(&mut self) {
        if self.quitting.is_none() {
            self.quitting = Some(Instant::now());
            self.harness.signal(SIGTERM);
        }
    }

    // ---- o lado: diff e terminal ----

    fn open(&self) -> Open {
        let min = if self.app.config.diff_side_by_side { SIDE } else { MIN_SIDE };
        Open {
            diff: self.diff.as_ref().map(|_| min),
            shell: self.shell_open,
            typing: self.typing == Pane::Shell,
            shell_last: self.shell_last,
            split: self.split,
            bar: self.bar,
        }
    }

    fn layout(&self) -> Layout {
        layout(self.size, self.open())
    }

    /// Antes de mostrar o diff ou o terminal: a barra encostada numa ponta esconderia um dos dois.
    fn raise(&mut self, shell: bool) {
        self.shell_last = shell;
        if self.bar <= 0.0 || self.bar >= 1.0 {
            self.bar = HALF;
        }
        self.dirty = true;
    }

    /// Mostra o diff. Se ele já está à vista, fecha.
    fn toggle_diff(&mut self) {
        let shown = self.layout().shows_diff();
        match self.diff.take() {
            Some(diff) if shown => {
                diff.close();
                self.dirty = true;
            }
            open => {
                self.diff = open.or_else(|| Diff::new(self.dir).ok());
                self.raise(false);
                if !self.layout().shows_diff() {
                    self.focus(Pane::Harness); // o terminal, com o teclado, cobria o diff
                }
            }
        }
    }

    /// Mostra o terminal. Se ele já está à vista, esconde, sem fechar.
    fn toggle_shell(&mut self) {
        if !self.layout().shows_shell() {
            return self.show_shell();
        }
        self.focus(Pane::Harness);
        (self.shell_open, self.dirty) = (false, true);
    }

    /// Mostra o terminal e passa o teclado para ele. Na primeira vez, abre o shell.
    fn show_shell(&mut self) {
        self.raise(true);
        if self.shell.is_none() {
            let at = layout(self.size, Open { shell: true, typing: true, ..self.open() });
            let size = at.pane(Pane::Shell).map_or((1, 1), |r| (r.width, r.height));
            self.shell = Term::open(SHELL, self.dir, size, &self.modes).ok();
        }
        self.shell_open = self.shell.is_some();
        if self.shell_open {
            self.focus(Pane::Shell);
        }
    }

    /// O shell terminou. Devolve a memória: o histórico dele pode ter alguns megabytes.
    fn end_shell(&mut self) {
        self.focus(Pane::Harness);
        (self.shell, self.shell_open, self.dirty) = (None, false, true);
        if self.grab == Grab::Pane(Pane::Shell) || self.grab == Grab::Bar {
            self.grab = Grab::None;
        }
        diff::give_back();
    }

    // ---- desenho ----

    fn draw(&mut self, out: &mut Screen) -> io::Result<()> {
        let at = self.layout();
        self.running = !at.shows_shell() && self.shell.as_ref().is_some_and(Term::busy);
        // o terminal mostra o quadro inteiro de uma vez, se souber fazer isso
        out.backend_mut().write_all(set_mode(2026, true).as_bytes())?;
        if std::mem::take(&mut self.stale) {
            out.resize(Rect::new(0, 0, self.size.0, self.size.1))?;
        }
        out.draw(|f| {
            let t = &self.app.theme;
            let buf = f.buffer_mut();
            if let (true, Some(area), Some(diff)) = (at.shows_diff(), at.diff, &mut self.diff) {
                diff.draw(buf, t, Look::new(&self.app.config), area);
            }
            if let Some(x) = at.split {
                draw_split(buf, t, x, at.harness, self.hover == Spot::Split || self.grab == Grab::Split);
            }
            if let Some(bar) = at.bar {
                draw_bar(buf, t, bar, self.hover == Spot::Bar || self.grab == Grab::Bar);
            }
            let mut cursor = None;
            let shell = self.shell.as_ref().map(|shell| (Pane::Shell, shell));
            for (pane, term) in [Some((Pane::Harness, &self.harness)), shell].into_iter().flatten() {
                let Some(area) = at.pane(pane) else { continue };
                term.draw(buf, area);
                let Some(spot) = cursor_in(term.screen(), area) else { continue };
                if pane == self.typing {
                    cursor = Some(spot);
                } else {
                    buf[spot].set_bg(t.line); // apagado: o teclado está no outro
                }
            }
            if at.header {
                let head = Header {
                    label: &self.label,
                    color: t.projects[self.color],
                    branch: self.branch.as_deref(),
                    shell: at.shows_shell(),
                    running: self.running,
                    diff: at.shows_diff(),
                    menu: self.menu.is_some(),
                    hover: self.hover,
                };
                head.draw(buf, t);
            }
            if let Some(open) = &self.menu {
                t.dim(buf);
                let name = crate::search::harness_name(&self.app.config.harness);
                open.menu.draw(f, t, &name, open.eye);
            } else if let Some(cursor) = cursor {
                f.set_cursor_position(cursor);
            }
        })?;
        out.backend_mut().write_all(set_mode(2026, false).as_bytes())?;
        Write::flush(out.backend_mut())?;
        (self.dirty, self.drawn) = (false, Instant::now());
        Ok(())
    }

    /// Quando desenhar: já, ou depois de completar o intervalo entre quadros. None = nada a desenhar.
    fn draw_at(&self) -> Option<Instant> {
        let shell = self.shell.as_ref().is_some_and(|shell| self.shell_open && shell.filter.sync);
        let wait = if self.harness.filter.sync || shell { SYNC_WAIT } else { FRAME };
        self.dirty.then(|| self.drawn + wait)
    }

    /// O tamanho que cada programa deve ter agora. O que está escondido fica com o que tinha.
    fn wanted(&self, pane: Pane) -> Option<(u16, u16)> {
        let at = self.layout();
        let area = if pane == Pane::Harness { Some(at.harness) } else { at.pane(pane) };
        area.map(|r| (r.width, r.height))
    }

    /// Quando avisar um programa do tamanho novo.
    fn resize_at(&self, pane: Pane) -> Option<Instant> {
        if pane == Pane::Shell && self.shell.is_none() {
            return None;
        }
        let wait = if matches!(self.grab, Grab::Split | Grab::Bar) { RESIZE } else { Duration::ZERO };
        self.wanted(pane).and_then(|size| self.pane(pane).resize_at(size, wait))
    }

    /// Avisa os programas quando o espaço deles muda.
    fn fit(&mut self) {
        for pane in [Pane::Harness, Pane::Shell] {
            if self.resize_at(pane).is_some_and(|t| t <= Instant::now()) {
                if let Some(size) = self.wanted(pane) {
                    self.pane_mut(pane).resize(size);
                    self.dirty = true;
                }
            }
        }
    }

    // ---- o loop ----

    fn run(&mut self, out: &mut Screen) -> io::Result<ExitStatus> {
        loop {
            self.fit();
            if self.draw_at().is_some_and(|t| t <= Instant::now()) {
                self.draw(out)?;
            }
            let ready = self.wait()?;

            if ready.harness {
                self.read(Pane::Harness);
            }
            if ready.shell {
                self.read(Pane::Shell);
                if let Some(shell) = self.shell.as_ref().filter(|shell| shell.closed) {
                    shell.signal(SIGHUP); // quase sempre já saiu. O aviso de que terminou vem por sinal
                }
            }
            if ready.diff && self.diff.as_mut().is_some_and(Diff::receive) {
                self.dirty = true;
            }
            if ready.signal || self.harness.closed {
                while matches!(self.signals.read(&mut [0; 64]), Ok(n) if n > 0) {}
                if self.killed.load(Ordering::Relaxed) {
                    self.quit();
                }
                // mesmo que o tamanho seja igual: ir e voltar depressa também estraga o que está na tela
                if self.winch.load(Ordering::Relaxed) {
                    self.measure()?;
                }
                match self.shell.as_ref().map(Term::state) {
                    Some(pty::State::Ended(_)) => self.end_shell(),
                    Some(pty::State::Stopped) => self.pane(Pane::Shell).signal(libc::SIGCONT),
                    Some(pty::State::Running) | None => {}
                }
                match self.harness.state() {
                    pty::State::Ended(status) => {
                        self.drain();
                        return Ok(status);
                    }
                    pty::State::Stopped => self.suspend()?,
                    pty::State::Running if self.harness.closed => std::thread::sleep(Duration::from_millis(10)),
                    pty::State::Running => {}
                }
            }
            if ready.keys && self.menu.is_none() {
                self.read_keys()?;
            }
            // também quando o menu acabou de abrir ou a janela mudou: o crossterm guarda o aviso do
            // tamanho e, se uma tecla chega junto com ele, ela só aparece quando vier outra
            if self.menu.is_some() && (ready.keys || ready.signal) {
                self.menu_input()?;
            }
            self.tick();
        }
    }

    /// O que acontece com a passagem do tempo.
    fn tick(&mut self) {
        let now = Instant::now();
        if let Some(open) = &mut self.menu {
            if now >= open.blink + BLINK {
                (open.eye, open.blink, self.dirty) = (!open.eye, now, true);
            }
        }
        if let Some(diff) = &mut self.diff {
            if diff.next().is_some_and(|t| t <= now) {
                diff.refresh();
            }
        }
        if self.info_at.is_some_and(|t| t <= now) {
            self.info_at = None;
            let branch = config::git_branch(self.dir);
            self.dirty |= branch != self.branch;
            self.branch = branch;
        }
        if self.quitting.is_some_and(|t| t.elapsed() > QUIT_WAIT) {
            self.harness.signal(libc::SIGKILL);
        }
    }

    /// Espera teclas, saída dos programas, um sinal, o git ou a hora de fazer algo.
    /// Todo prazo daqui tem que sumir ou andar depois de atendido, senão o loop nunca dorme.
    fn wait(&mut self) -> io::Result<Ready> {
        let next = [
            self.draw_at(),
            self.resize_at(Pane::Harness),
            self.resize_at(Pane::Shell),
            self.info_at,
            self.menu.as_ref().map(|m| m.blink + BLINK),
            self.diff.as_ref().and_then(Diff::next),
            self.quitting.map(|_| Instant::now() + Duration::from_millis(200)),
        ];
        let wait = next.into_iter().flatten().min().map(|t| t.saturating_duration_since(Instant::now()));
        // arredonda para cima: acordar antes da hora só gastaria outra volta
        let ms = wait.map_or(-1, |t| t.as_micros().div_ceil(1000) as i32);

        let entry = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds = [
            entry(0),
            self.harness.waits(),
            self.shell.as_ref().map_or(entry(-1), Term::waits),
            entry(self.signals.as_raw_fd()),
            entry(self.diff.as_ref().map_or(-1, |d| d.fd())),
        ];
        // SAFETY: `fds` é um vetor local.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) } < 0 {
            let e = io::Error::last_os_error();
            let signal = Ready { signal: true, ..Ready::default() };
            return if e.kind() == io::ErrorKind::Interrupted { Ok(signal) } else { Err(e) };
        }
        // o terminal fechou: sair já. Os pseudo-terminais fecham junto e o kernel avisa quem estiver
        // neles (SIGHUP)
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err(io::Error::other("o terminal fechou"));
        }
        for (fd, pane) in [(fds[1], Pane::Harness), (fds[2], Pane::Shell)] {
            if fd.revents & libc::POLLOUT != 0 {
                self.pane_mut(pane).flush();
            }
        }
        let [keys, harness, shell, signal, diff] =
            fds.map(|fd| fd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0);
        Ok(Ready { keys, harness, shell, signal, diff })
    }

    // ---- teclado e mouse ----

    fn read_keys(&mut self) -> io::Result<()> {
        let mut buf = [0; 1 << 14];
        let n = pty::read_tty(&mut buf);
        if n == 0 {
            self.quit(); // o terminal fechou
            return Ok(());
        }
        if self.typing == Pane::Harness && buf[..n] == [CTRL_Z] && self.harness.reads_ctrl_z() {
            return self.suspend();
        }
        let mut bytes = std::mem::take(&mut self.partial);
        bytes.extend_from_slice(&buf[..n]);
        // com o teclado em quem perguntou, a resposta já chega no lugar certo
        let asker = self.asked.filter(|(pane, when)| *pane != self.typing && when.elapsed() < REPLY_WAIT);
        let (inputs, partial) = split_input(&bytes, asker.is_some());
        self.partial = partial;
        for input in inputs {
            match input {
                Input::Keys(keys) => self.press(&keys),
                Input::Reply(bytes) => {
                    let term = self.pane_mut(asker.map_or(self.typing, |(pane, _)| pane));
                    term.push(&bytes);
                    term.flush();
                }
                Input::Menu => self.open_menu(),
                Input::Diff => self.toggle_diff(),
                Input::Shell => self.toggle_shell(),
                Input::Swap(key) => match (self.typing, &self.shell) {
                    (Pane::Shell, _) => self.focus(Pane::Harness),
                    (Pane::Harness, Some(_)) => self.show_shell(),
                    (Pane::Harness, None) => self.press(key),
                },
                Input::Mouse(b, x, y, up) => self.mouse(b, x, y, up),
            }
        }
        Ok(())
    }

    /// Teclas para quem está com o teclado.
    fn press(&mut self, keys: &[u8]) {
        let term = self.pane_mut(self.typing);
        term.push(keys);
        term.flush();
        let scrolled = term.look_back(0);
        self.dirty |= scrolled;
    }

    /// O que está em (x, y). `press`: a divisão aceita uma coluna de erro.
    fn spot(&self, at: &Layout, x: u16, y: u16, press: bool) -> Spot {
        if at.header && y == 0 {
            let button = buttons(self.size.0, self.running).iter().find(|b| (b.3..b.3 + b.4).contains(&x)).map(|b| b.0);
            let in_tag = x < tag(&self.label, self.size.0, self.running).2;
            return button.map_or(if in_tag { Spot::Tag } else { Spot::None }, Spot::Button);
        }
        let here = Position::new(x, y);
        let inside = |area: Option<Rect>| area.is_some_and(|r| r.contains(here));
        match () {
            _ if at.split.is_some_and(|s| x.abs_diff(s) <= press as u16) => Spot::Split,
            _ if inside(at.bar) => Spot::Bar,
            _ if inside(at.diff) => Spot::Diff,
            _ if inside(at.shell) => Spot::Pane(Pane::Shell),
            _ if inside(at.pane(Pane::Harness)) => Spot::Pane(Pane::Harness),
            _ => Spot::None,
        }
    }

    fn mouse(&mut self, b: u16, x: u16, y: u16, up: bool) {
        let at = self.layout();
        let (moving, wheel) = (b & 32 != 0, b & 64 != 0);
        let press = !moving && !wheel && !up && b & 3 == 0;
        if moving && b & 3 == 3 {
            self.grab = Grab::None; // andou sem botão: o aviso de que soltou se perdeu
        }

        match self.grab {
            Grab::Pane(pane) => {
                self.pane_mouse(&at, pane, b, x, y, up);
                if up {
                    self.grab = Grab::None;
                }
                return;
            }
            Grab::None => {}
            grab => {
                match grab {
                    _ if up => self.grab = Grab::None,
                    Grab::Split => self.split = x as f32 / self.size.0.max(1) as f32,
                    Grab::Bar => self.drag_bar(&at, y),
                    _ => {
                        if let Some(diff) = &mut self.diff {
                            diff.drag(y);
                        }
                    }
                }
                self.dirty = true;
                return;
            }
        }

        let spot = self.spot(&at, x, y, press);
        // no meio dos programas e do diff nada muda de cor: não vale um quadro novo
        let hover = if matches!(spot, Spot::Pane(_) | Spot::Diff) { Spot::None } else { spot };
        if hover != self.hover {
            (self.hover, self.dirty) = (hover, true);
        }
        if let Spot::Pane(pane) = spot {
            if !moving && !wheel && !up {
                self.grab = Grab::Pane(pane);
                self.focus(pane);
            }
            return self.pane_mouse(&at, pane, b, x, y, up);
        }
        if press {
            let double = self.clicked.0 == spot && self.clicked.1.elapsed() < DOUBLE;
            self.clicked = (spot, Instant::now());
            self.dirty = true;
            match spot {
                Spot::Tag => self.color = projects::next_color(self.dir),
                Spot::Button(Button::Menu) => self.open_menu(),
                Spot::Button(Button::Diff) => self.toggle_diff(),
                Spot::Button(Button::Shell) => self.toggle_shell(),
                Spot::Split => {
                    self.grab = Grab::Split;
                    if double {
                        self.split = HALF;
                    }
                }
                Spot::Bar => {
                    self.grab = Grab::Bar;
                    if double {
                        self.bar = HALF;
                    }
                }
                Spot::Diff => {
                    if self.diff.as_mut().is_some_and(|diff| diff.click(x, y)) {
                        self.grab = Grab::Scroll;
                    }
                }
                Spot::Pane(_) | Spot::None => {}
            }
        } else if let (true, Spot::Diff, Some(diff)) = (wheel, spot, &mut self.diff) {
            diff.wheel(x, y, b & 1 == 1);
            self.dirty = true;
        }
    }

    fn pane_mouse(&mut self, at: &Layout, pane: Pane, b: u16, x: u16, y: u16, up: bool) {
        let Some(area) = at.pane(pane) else { return };
        let term = self.pane_mut(pane);
        let scrolled = term.mouse(area, b, x, y, up);
        term.flush();
        self.dirty |= scrolled;
    }

    /// Encostada em cima, o terminal ocupa tudo e fica com o teclado. Embaixo, ele some e o teclado
    /// volta para o harness.
    fn drag_bar(&mut self, at: &Layout, y: u16) {
        let Some((diff, shell)) = at.diff.zip(at.shell) else { return };
        self.bar = bar_at(y.saturating_sub(diff.y), diff.height + 1 + shell.height);
        if self.bar <= 0.0 {
            self.focus(Pane::Shell);
        } else if self.bar >= 1.0 {
            self.focus(Pane::Harness);
        }
    }

    // ---- o menu ----

    /// Abre o menu por cima. O harness continua trabalhando atrás dele.
    fn open_menu(&mut self) {
        self.menu = Some(OpenMenu { menu: Menu::new(), eye: true, blink: Instant::now() });
        // com o menu aberto, quem recebe o mouse é ele, inclusive o aviso de que o botão soltou
        (self.grab, self.hover, self.dirty) = (Grab::None, Spot::None, true);
    }

    fn menu_input(&mut self) -> io::Result<()> {
        let menu_button = buttons(self.size.0, self.running)[0];
        // com zero, o `use-dev-tty` do crossterm nem olha o teclado
        while event::poll(Duration::from_millis(1))? {
            let Some(open) = &mut self.menu else { break };
            let answer = match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => open.menu.key(key, &self.app.config),
                // o botão do header também fecha
                Event::Mouse(ev)
                    if ev.row == 0
                        && ev.kind == MouseEventKind::Down(MouseButton::Left)
                        && (menu_button.3..menu_button.3 + menu_button.4).contains(&ev.column) =>
                {
                    Answer::Back
                }
                Event::Mouse(ev) => {
                    open.menu.mouse(ev, Rect::new(0, 0, self.size.0, self.size.1), &self.app.config)
                }
                _ => continue,
            };
            (open.eye, open.blink, self.dirty) = (true, Instant::now(), true);
            match answer {
                Answer::None => {}
                Answer::Back => self.menu = None,
                Answer::Quit => {
                    self.menu = None;
                    self.quit();
                }
                Answer::Changed(cfg) => {
                    let result = self.app.save(cfg);
                    open.menu.saved(result);
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Ready {
    keys: bool,
    harness: bool,
    shell: bool,
    signal: bool,
    diff: bool,
}

// ---- peças da tela ----

/// Onde o cursor do programa aparece, se ele está à vista.
fn cursor_in(screen: &vt100::Screen, area: Rect) -> Option<Position> {
    let (y, x) = screen.cursor_position();
    let spot = Position::new(area.x + x, area.y + y);
    (!screen.hide_cursor() && screen.scrollback() == 0 && area.contains(spot)).then_some(spot)
}

struct Header<'a> {
    label: &'a str,
    color: Color,
    branch: Option<&'a str>,
    /// O que está à vista: o botão fica aceso.
    shell: bool,
    diff: bool,
    menu: bool,
    running: bool,
    hover: Spot,
}

impl Header<'_> {
    fn draw(&self, buf: &mut Buffer, t: &Theme) {
        let cols = buf.area.width;
        let bar = Rect { height: 1, ..buf.area };
        for pos in bar.positions() {
            buf[pos].reset();
        }
        buf.set_style(bar, Style::new().fg(t.fg).bg(t.select));
        let paint = |buf: &mut Buffer, x: u16, width: u16, color: Color| {
            buf.set_style(Rect { x, y: 0, width, height: 1 }.intersection(bar), Style::new().bg(color));
        };

        let (parent, name, w) = tag(self.label, cols, self.running);
        put(buf, 1, 0, t.span(mix(self.color, t.paper, 0.72), parent.to_string()));
        put(buf, 1 + Span::raw(parent).width() as u16, 0, t.strong(t.paper, name));
        paint(buf, 0, w, if self.hover == Spot::Tag { mix(self.color, t.fg, 0.35) } else { self.color });

        // a branch cabe inteira ou some
        let room = buttons(cols, self.running)[2].3.saturating_sub(w + 3) as usize;
        if let Some(branch) = self.branch.filter(|b| Span::raw(*b).width() <= room) {
            put(buf, w + 2, 0, t.span(t.muted, branch.to_string()));
        }

        for (id, name, key, x, w) in buttons(cols, self.running) {
            let on = match id {
                Button::Shell => self.shell,
                Button::Diff => self.diff,
                Button::Menu => self.menu,
            };
            let back = match (on, self.hover == Spot::Button(id)) {
                (true, _) => t.accent,
                (false, true) => t.line,
                (false, false) => mix(t.select, t.fg, 0.09),
            };
            put(buf, x + 1, 0, t.strong(if on { t.paper } else { t.accent }, name));
            if name.starts_with('●') {
                put(buf, x + 1, 0, t.span(t.added, "●"));
            }
            put(buf, (x + w).saturating_sub(1 + key.len() as u16), 0, t.span(if on { t.line } else { t.muted }, key));
            paint(buf, x, w, back);
        }
    }
}

/// Cor de uma divisão: clara com o mouse em cima, e o puxador mais forte que a linha.
fn split_color(t: &Theme, active: bool, grip: bool) -> Color {
    match (active, grip) {
        (true, _) => t.accent,
        (false, true) => t.muted,
        (false, false) => t.line,
    }
}

/// A linha da divisão, com uma parte mais grossa no meio para mostrar que dá para arrastar.
fn draw_split(buf: &mut Buffer, t: &Theme, x: u16, body: Rect, active: bool) {
    let middle = body.y + body.height / 2;
    for y in body.y..body.bottom() {
        let grip = y.abs_diff(middle) <= 2;
        buf[(x, y)].reset();
        put(buf, x, y, t.span(split_color(t, active, grip), if grip { "┃" } else { "│" }));
    }
}

/// A mesma linha, deitada, entre o diff e o terminal.
fn draw_bar(buf: &mut Buffer, t: &Theme, bar: Rect, active: bool) {
    let middle = bar.x + bar.width / 2;
    for x in bar.x..bar.right() {
        let grip = (middle.saturating_sub(GRIP)..middle + GRIP).contains(&x);
        buf[(x, bar.y)].reset();
        put(buf, x, bar.y, t.span(split_color(t, active, grip), if grip { "━" } else { "─" }));
    }
    // emenda com a linha em pé
    let corner = &mut buf[(bar.x - 1, bar.y)];
    let joint = if corner.symbol() == "┃" { "┠" } else { "├" };
    corner.set_symbol(joint);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Open = Open { diff: None, shell: false, typing: false, shell_last: false, split: HALF, bar: HALF };
    const DIFF: Open = Open { diff: Some(MIN_SIDE), ..NOTHING };
    const BOTH: Open = Open { shell: true, typing: true, ..DIFF };

    #[test]
    fn separa_mouse_teclas_e_atalhos() {
        let (out, rest) = split_input(b"ab\x1b[<35;10;4Mc\x1b[A\x1bOR\x1b[<0;1;1m\x1b[12~\x1bOS\x1b[15~\x1b[<0;5", false);
        let keys = |s: &[u8]| Input::Keys(s.to_vec());
        assert_eq!(
            out,
            [
                keys(b"ab"),
                Input::Mouse(35, 9, 3, false),
                keys(b"c\x1b[A"),
                Input::Diff,
                Input::Mouse(0, 0, 0, true),
                Input::Menu,
                Input::Shell,
                Input::Swap(b"\x1b[15~"),
            ]
        );
        assert_eq!(rest, b"\x1b[<0;5"); // completa na próxima leitura
        assert_eq!(split_input(b"\x1b", false).0, [keys(b"\x1b")]); // Esc sozinho não espera
    }

    #[test]
    fn separa_as_respostas_do_terminal() {
        let reply = |s: &[u8]| Input::Reply(s.to_vec());
        let keys = |s: &[u8]| Input::Keys(s.to_vec());
        let all = b"a\x1b[?64;1c\x1b[>65;1c\x1b[0nb\x1b]11;rgb:1e/1f/22\x1b\\\x1b[A\x1bP1+r54\x1b\\\x1b[?2031;2$y\x1b[3~\x1b[I";
        assert_eq!(
            split_input(all, true).0,
            [
                keys(b"a"),
                reply(b"\x1b[?64;1c"),
                reply(b"\x1b[>65;1c"),
                reply(b"\x1b[0n"),
                keys(b"b"),
                reply(b"\x1b]11;rgb:1e/1f/22\x1b\\"),
                keys(b"\x1b[A"),
                reply(b"\x1bP1+r54\x1b\\"),
                reply(b"\x1b[?2031;2$y"),
                keys(b"\x1b[3~\x1b[I"),
            ]
        );
        assert_eq!(split_input(all, false).0, [keys(all)]); // quem perguntou está com o teclado
        for half in [&b"\x1b[?64"[..], b"\x1b]11;rgb", b"\x1bP1+r\x1b"] {
            assert_eq!(split_input(half, true), (Vec::new(), half.to_vec()));
        }
        assert_eq!(split_input(b"\x1b[1", true).0, [keys(b"\x1b[1")]);
    }

    #[test]
    fn divide_a_tela() {
        let l = layout((100, 30), NOTHING);
        assert_eq!((l.harness, l.diff, l.shell), (Rect::new(0, 1, 100, 29), None, None));
        let l = layout((100, 30), DIFF);
        assert_eq!((l.harness.width, l.split, l.diff), (50, Some(50), Some(Rect::new(51, 1, 49, 29))));
        assert_eq!(layout((100, 30), Open { split: 0.0, ..DIFF }).harness.width, MIN_HARNESS);
        assert_eq!(layout((100, 30), Open { split: 1.0, ..DIFF }).diff.unwrap().width, MIN_SIDE);
        // lado a lado: passa da metade se precisar, e sem espaço cobre o harness
        let side = Open { diff: Some(SIDE), ..NOTHING };
        assert_eq!(layout((180, 30), side).diff.unwrap().width, 89);
        assert_eq!(layout((120, 30), side).diff.unwrap().width, SIDE);
        assert_eq!(layout((108, 30), side).split, None);
        // estreito: o diff cobre, e o harness não muda de tamanho
        let l = layout((60, 30), DIFF);
        assert_eq!((l.harness, l.diff, l.split), (Rect::new(0, 1, 60, 29), Some(Rect::new(0, 1, 60, 29)), None));
        assert!(l.covered() && !layout((60, 5), NOTHING).header);
    }

    #[test]
    fn diff_e_terminal_dividem_o_lado() {
        let area = |y, height| Some(Rect::new(51, y, 49, height));
        // um só usa o lado inteiro
        assert_eq!(layout((100, 30), Open { diff: None, ..BOTH }).shell, area(1, 29));
        let l = layout((100, 30), BOTH);
        assert_eq!((l.harness.width, l.diff, l.bar, l.shell), (50, area(1, 14), area(15, 1), area(16, 14)));
        // nas pontas, a barra continua à vista
        let up = layout((100, 30), Open { bar: 0.0, ..BOTH });
        assert_eq!((up.bar, up.shell, up.shows_diff()), (area(1, 1), area(2, 28), false));
        let down = layout((100, 30), Open { bar: 1.0, ..BOTH });
        assert_eq!((down.bar, down.diff, down.shows_shell()), (area(29, 1), area(1, 28), false));
        // no meio, os dois sempre têm o mínimo
        assert_eq!(layout((100, 30), Open { bar: 0.05, ..BOTH }).diff, area(1, MIN_DIFF_ROWS));
        assert_eq!(layout((100, 30), Open { bar: 0.98, ..BOTH }).shell, area(27, MIN_SHELL_ROWS));

        // baixo: só o último aberto, ou quem está com o teclado
        let low = Open { typing: false, ..BOTH };
        assert_eq!((layout((100, 12), low).diff, layout((100, 12), low).shell), (area(1, 11), None));
        assert_eq!(layout((100, 12), Open { shell_last: true, ..low }).shell, area(1, 11));
        assert_eq!(layout((100, 12), BOTH).shell, area(1, 11));
        // estreito: o teclado escolhe quem aparece
        let narrow = |open| layout((60, 30), open);
        assert!(narrow(BOTH).shows_shell() && !narrow(BOTH).shows_diff());
        assert!(narrow(low).shows_diff() && !narrow(low).shows_shell());
        assert!(!narrow(Open { diff: None, ..low }).covered());
        // nenhum tamanho quebra
        for (cols, rows) in (0..120).flat_map(|c| (0..40).map(move |r| (c, r))) {
            for bar in [0.0, 0.3, 1.0] {
                let l = layout((cols, rows), Open { bar, ..BOTH });
                let areas = [Some(l.harness), l.diff, l.bar, l.shell];
                assert!(areas.iter().flatten().all(|r| r.right() <= cols && r.bottom() <= rows), "{cols}x{rows} {l:?}");
            }
        }
    }

    #[test]
    fn barra_encosta_nas_pontas() {
        assert_eq!((bar_at(0, 29), bar_at(3, 29)), (0.0, 0.0));
        assert_eq!((bar_at(27, 29), bar_at(28, 29), bar_at(99, 29)), (1.0, 1.0, 1.0));
        for y in 4..27 {
            let bar = bar_at(y, 29);
            assert!(bar > 0.0 && bar < 1.0);
            let at = layout((100, 30), Open { bar, ..BOTH }).bar.unwrap().y - 1;
            assert_eq!(at, y.clamp(MIN_DIFF_ROWS, 28 - MIN_SHELL_ROWS)); // a barra fica embaixo do ponteiro
        }
    }

    #[test]
    fn header_em_qualquer_largura() {
        let t = crate::theme::for_config(&config::Config::default()).0;
        let text = |cols: u16, running: bool| -> String {
            let mut buf = Buffer::empty(Rect::new(0, 0, cols, 2));
            let head = Header {
                label: "cliente/loja",
                color: t.projects[0],
                branch: Some("main"),
                shell: true,
                diff: false,
                menu: false,
                running,
                hover: Spot::None,
            };
            head.draw(&mut buf, &t);
            (0..cols).map(|x| buf[(x, 0)].symbol().to_string()).collect()
        };
        assert_eq!(
            text(100, false),
            " cliente/loja   main".to_string() + &" ".repeat(46) + " terminal F4   diff F3   menu F2  "
        );
        assert!(text(100, true).contains(" ● terminal F4   diff F3 "));
        assert!(text(76, false).starts_with(" cliente/loja   main   "));
        assert!(text(50, false).starts_with(" loja   main "));
        assert!(text(36, false).starts_with(" loja ") && !text(36, false).contains("main"));
        for cols in 0..120 {
            text(cols, cols % 2 == 0);
            let [menu, diff, shell] = buttons(cols, false);
            assert!(cols < 28 || shell.3 + shell.4 < diff.3 && diff.3 + diff.4 < menu.3 && menu.3 + menu.4 < cols);
        }
        assert_eq!(title("cliente/loja"), "\x1b]2;loja · devtator\x07");
    }

    /// Quanto custa um quadro. `cargo test --release mede -- --ignored --nocapture`
    #[test]
    #[ignore = "só mede"]
    fn mede_o_quadro() {
        let area = Rect::new(0, 0, 180, 45);
        let (mut a, mut b) = (Buffer::empty(area), Buffer::empty(area));
        let t = crate::theme::for_config(&config::Config::default()).0;
        let time = |what: &str, f: &mut dyn FnMut()| {
            let start = Instant::now();
            (0..2000).for_each(|_| f());
            println!("{what:45} {:9.1} µs", start.elapsed().as_secs_f64() * 1e6 / 2000.0);
        };
        let head = Header {
            label: "cliente/loja",
            color: t.projects[0],
            branch: Some("main"),
            shell: true,
            diff: true,
            menu: false,
            running: false,
            hover: Spot::None,
        };
        time("header", &mut || head.draw(&mut a, &t));
        time("divisão", &mut || draw_split(&mut a, &t, 90, Rect::new(0, 1, 90, 44), false));
        time("barra", &mut || draw_bar(&mut a, &t, Rect::new(91, 22, 89, 1), false));
        time("comparar com o quadro anterior", &mut || drop(a.diff(&b)));
        time("limpar o quadro", &mut || b.reset());
        time("apagar atrás do menu", &mut || t.dim(&mut b));
    }
}
