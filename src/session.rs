//! O harness aberto dentro do devtator.
//!
//! O harness roda num pseudo-terminal e desenha num emulador na memória. O devtator monta a tela:
//! o header em cima, o harness embaixo e, se você pedir, o git diff e um terminal ao lado. Só o que
//! mudou de um quadro para o outro vai para o terminal de verdade.

use std::io::{self, BufWriter, Stdout, Write};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use ratatui::{Terminal, TerminalOptions, Viewport};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::crossterm::terminal;
use ratatui::layout::{Position, Rect};
use ratatui::prelude::CrosstermBackend;
use ratatui::style::{Color, Style};
use ratatui::text::Span;

use crate::diff::{Diff, Look, SIDE};
use crate::diff_path::{self, DiffPath};
use crate::filter::set_mode;
use crate::letters::put;
use crate::menu::{Answer, Menu};
use crate::panes::{Cut, Id, Place, Shells};
use crate::shell_menu::{self, Item, ShellMenu};
use crate::sys::Keyboard;
use crate::term::Term;
use crate::theme::{Theme, cut, mix};
use crate::{App, BLINK, clipboard, config, projects, sys, usage};

/// As teclas do devtator nos terminais comuns, no console do Linux e no protocolo novo de teclado.
const F2: [&[u8]; 4] = [b"\x1bOQ", b"\x1b[12~", b"\x1b[[B", b"\x1b[Q"];
const F3: [&[u8]; 3] = [b"\x1bOR", b"\x1b[13~", b"\x1b[[C"];
const F4: [&[u8]; 4] = [b"\x1bOS", b"\x1b[14~", b"\x1b[[D", b"\x1b[S"];
const F5: [&[u8]; 2] = [b"\x1b[15~", b"\x1b[[E"];
const F6: [&[u8]; 1] = [b"\x1b[17~"];
const SHIFT_F3: [&[u8]; 2] = [b"\x1b[1;2R", b"\x1b[13;2~"];
const SHIFT_F5: [&[u8]; 1] = [b"\x1b[15;2~"];
const CTRL_C: u8 = 0x03;
const CTRL_Z: u8 = 0x1a;
/// O que o emulador manda no Ctrl+Backspace. Para o shell e o Claude é o mesmo que apagar uma letra.
const CTRL_BACKSPACE: u8 = 0x08;
/// Alt+Backspace: no Claude, apaga a palavra. No shell, é o `sys::shell_erase_word`.
const ERASE_WORD: &[u8] = b"\x1b\x7f";
/// O terminal de verdade ganhou e perdeu o foco.
const FOCUS_IN: &[u8] = b"\x1b[I";
const FOCUS_OUT: &[u8] = b"\x1b[O";
/// Guarda o título da janela e devolve ele ao sair.
pub const TITLE_SAVE: &str = "\x1b[22;2t";
pub const TITLE_BACK: &str = "\x1b[23;2t";
/// Mouse inteiro para o devtator, que repassa aos programas o que é deles.
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l";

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
/// Dois cliques dentro deste tempo: numa divisão voltam à metade, num terminal selecionam a palavra.
const DOUBLE: Duration = Duration::from_millis(400);
/// Quanto esperar o harness ou um terminal fechar sozinho.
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
    Shell(Id),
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
    /// Trocar o teclado de lugar, ir para o próximo terminal e abrir o menu dele. A tecla vai junto:
    /// sem terminal aberto, ela é do harness.
    Swap(&'static [u8]),
    Next(&'static [u8]),
    ShellMenu(&'static [u8]),
    DiffPath,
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
            .or_else(|| starts(&F5).map(|k| (Input::Swap(k), k)))
            .or_else(|| starts(&F6).map(|k| (Input::ShellMenu(k), k)))
            .or_else(|| starts(&SHIFT_F3).map(|k| (Input::DiffPath, k)))
            .or_else(|| starts(&SHIFT_F5).map(|k| (Input::Next(k), k)));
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

/// Só Ctrl+C, uma ou mais vezes? No protocolo novo de teclado, que o Claude liga, ele é `ESC [ 99 ; 5 u`.
fn is_ctrl_c(mut keys: &[u8]) -> bool {
    /// Caps Lock e Num Lock, que podem vir junto.
    const LOCKS: u16 = 64 | 128;
    while let Some(first) = keys.first() {
        if *first == CTRL_C {
            keys = &keys[1..];
            continue;
        }
        let Some(end) = keys.iter().position(|k| *k == b'u') else { return false };
        let args = keys[..end].strip_prefix(b"\x1b[").and_then(|args| std::str::from_utf8(args).ok());
        let Some((codes, held)) = args.and_then(|args| args.split_once(';')) else { return false };
        // `1089::99`: num teclado russo, a letra e a tecla de sempre
        let held = held.split([':', ';']).next().and_then(|n| n.parse::<u16>().ok()).unwrap_or(1);
        if !codes.split(':').any(|code| code == "99") || held.saturating_sub(1) & !LOCKS != 4 {
            return false;
        }
        keys = &keys[end + 1..];
    }
    true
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
    /// A pasta de onde o diff vem.
    DiffPath,
    /// A linha entre dois terminais.
    Line(usize),
    Pane(Pane),
}

/// Quem recebe o mouse enquanto o botão está apertado.
#[derive(Clone, Copy, PartialEq)]
enum Grab {
    None,
    Pane(Pane),
    /// Selecionando o texto de um terminal.
    Select(Id),
    /// Selecionando o código do diff.
    Code,
    Split,
    Bar,
    Line(usize),
    Scroll,
}

// ---- a sessão ----

type Screen = Terminal<CrosstermBackend<BufWriter<Stdout>>>;

struct OpenMenu {
    menu: Menu,
    eye: bool,
    blink: Instant,
}

/// O que está aberto por cima, junto do que foi clicado. Como no menu, o teclado e o mouse são dele.
enum Pop {
    Shell(ShellMenu),
    DiffPath(DiffPath),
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
    shells: Option<Shells>,
    /// Os que saíram da tela e ainda não terminaram.
    ending: Vec<(Term, Instant)>,
    shell_open: bool,
    shell_last: bool,
    /// Há um terminal fora da vista com algo rodando. Vale o que foi desenhado por último.
    running: bool,
    /// Quem está com o teclado.
    typing: Pane,
    /// O último clique foi no diff: copiar e rolar são dele. Qualquer outra tecla volta para o `typing`.
    on_diff: bool,
    /// Quem fez a última pergunta ao terminal, e quando.
    asked: Option<(Pane, Instant)>,
    modes: sys::Modes,
    /// O teclado está com um menu, e os ajustes que o programa pediu estão desfeitos no terminal.
    lent: bool,

    /// Os avisos do sistema: pedido para fechar, programa que terminou, janela que mudou de tamanho.
    events: sys::Events,
    /// Tamanho do terminal de verdade, e se o próximo quadro começa de uma tela limpa, com ele.
    size: (u16, u16),
    stale: bool,
    /// Um aviso de mouse ou uma resposta que chegou pela metade.
    partial: Vec<u8>,

    menu: Option<OpenMenu>,
    pop: Option<Pop>,
    diff: Option<Diff>,
    /// De onde o diff vem. Continua valendo depois de fechar o painel.
    diff_dir: PathBuf,
    split: f32,
    bar: f32,
    grab: Grab,
    hover: Spot,
    clicked: (Spot, Instant),
    /// O último clique num texto: onde, quantos seguidos e quando.
    taps: (Position, u8, Instant),

    /// Algo mudou e ainda não foi desenhado.
    dirty: bool,
    /// A mudança veio da pessoa: desenhar já.
    hurry: bool,
    drawn: Instant,
    quitting: Option<Instant>,
}

/// Abre o harness em `dir` com o comando `cmd` e volta quando ele fecha, com o código de saída dele.
pub fn run(app: &mut App, dir: &Path, cmd: &str) -> io::Result<u8> {
    let events = sys::Events::new()?;
    let size = terminal::size()?;
    let modes = sys::modes()?;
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
        shells: None,
        ending: Vec::new(),
        shell_open: false,
        shell_last: false,
        running: false,
        typing: Pane::Harness,
        on_diff: false,
        asked: None,
        modes,
        lent: false,
        events,
        size,
        stale: false,
        partial: Vec::new(),
        menu: None,
        pop: None,
        diff: None,
        diff_dir: dir.to_path_buf(),
        split: HALF,
        bar: HALF,
        grab: Grab::None,
        hover: Spot::None,
        clicked: (Spot::None, long_ago),
        taps: (Position::ORIGIN, 0, long_ago),
        dirty: true,
        hurry: false,
        drawn: long_ago,
        quitting: None,
    };
    session.enter()?;
    // tamanho fixo: quem muda é o `draw`. Senão o ratatui mediria a janela de novo no meio do quadro,
    // e o que o layout calculou com o tamanho de antes cairia fora da tela
    let viewport = Viewport::Fixed(Rect::new(0, 0, size.0, size.1));
    let backend = CrosstermBackend::new(BufWriter::with_capacity(1 << 16, io::stdout()));
    let result = Terminal::with_options(backend, TerminalOptions { viewport }).and_then(|mut out| {
        let result = session.run(&mut out);
        sys::mute_if_closed(); // antes de soltar o `out`, que ainda escreve
        result
    });
    session.leave()?;
    // o que o harness deixou na tela normal fica no terminal depois de sair, com o histórico.
    // Ex.: a conversa do Codex, ou o erro de um comando que não abriu
    let rest = session.harness.rest();
    if !rest.is_empty() {
        sys::write_out(format!("{rest}\x1b[0m\n").as_bytes())?;
    }
    let status = result?;
    if session.quitting.is_some() {
        return Ok(0); // saiu pelo menu: o harness foi fechado de propósito
    }
    Ok(sys::code(status))
}

impl Session<'_> {
    // ---- entrar e sair da tela ----

    fn enter(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        sys::keyboard(Keyboard::Bytes);
        let mut out = format!("\x1b[?1049h\x1b[2J{MOUSE_ON}{}", title(&self.label)).into_bytes();
        out.extend(self.pane(self.typing).filter.apply());
        sys::write_out(&out)
    }

    /// Deixa o terminal como estava, inclusive o que um programa ligou e não teve tempo de desligar.
    fn leave(&mut self) -> io::Result<()> {
        let mut out = MOUSE_OFF.as_bytes().to_vec();
        if !self.lent {
            out.extend(self.pane(self.typing).filter.undo());
        }
        out.extend(b"\x1b>\x1b[0 q\x1b[0m\x1b[?25h\x1b[?1049l");
        let written = sys::write_out(&out);
        terminal::disable_raw_mode()?;
        written
    }

    // ---- os programas ----

    /// O programa daquele lado. Se o terminal já fechou, é o harness.
    fn pane(&self, pane: Pane) -> &Term {
        match pane {
            Pane::Shell(id) => self.shells.as_ref().and_then(|s| s.get(id)).unwrap_or(&self.harness),
            Pane::Harness => &self.harness,
        }
    }

    fn pane_mut(&mut self, pane: Pane) -> &mut Term {
        match pane {
            Pane::Shell(id) => self.shells.as_mut().and_then(|s| s.get_mut(id)).unwrap_or(&mut self.harness),
            Pane::Harness => &mut self.harness,
        }
    }

    fn shell_ids(&self) -> Vec<Id> {
        self.shells.iter().flat_map(Shells::iter).map(|(id, _)| id).collect()
    }

    /// O terminal que está com o teclado, ou o último que esteve.
    fn active(&self) -> Pane {
        self.shells.as_ref().map_or(Pane::Harness, |s| Pane::Shell(s.active))
    }

    /// Onde ficou cada terminal.
    fn place(&self, at: &Layout) -> Place {
        match (&self.shells, at.shell) {
            (Some(shells), Some(area)) => shells.place(area),
            _ => Place::default(),
        }
    }

    /// A área de um programa, se ela está à vista.
    fn area(&self, at: &Layout, pane: Pane) -> Option<Rect> {
        match pane {
            Pane::Harness => (!at.covered()).then_some(at.harness),
            Pane::Shell(id) => self.place(at).pane(id),
        }
    }

    /// Passa o teclado para `pane`: desfaz no terminal os ajustes de um e refaz os do outro.
    fn focus(&mut self, pane: Pane) {
        self.dirty |= std::mem::take(&mut self.on_diff);
        if pane == self.typing {
            return;
        }
        if !self.lent {
            let mut out = self.pane(self.typing).filter.undo();
            out.extend(self.pane(pane).filter.apply());
            drop(sys::write_out(&out)); // se o terminal fechou, o loop percebe
        }
        for (pane, event) in [(self.typing, FOCUS_OUT), (pane, FOCUS_IN)] {
            let term = self.pane_mut(pane);
            if term.filter.wants_focus() {
                term.push(event);
                term.flush();
            }
        }
        (self.typing, self.dirty) = (pane, true);
        if let (Pane::Shell(id), Some(shells)) = (pane, &mut self.shells) {
            shells.active = id;
        }
    }

    fn read(&mut self, pane: Pane) -> bool {
        let shown = self.area(&self.layout(), pane).is_some();
        let typing = self.typing == pane && !self.lent;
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
        if !shown && matches!(pane, Pane::Shell(_)) {
            self.dirty |= self.running != self.hidden_busy(&self.layout());
        }
        heard.changed
    }

    /// Os terminais estão fora da vista com algo rodando?
    fn hidden_busy(&self, at: &Layout) -> bool {
        !at.shows_shell() && self.shells.as_ref().is_some_and(Shells::busy)
    }

    /// O resto da saída do harness, depois que ele terminou. No quit, espera os processos dele que
    /// ainda estiverem salvando.
    fn drain(&mut self) {
        let start = Instant::now();
        loop {
            let changed = self.read(Pane::Harness);
            let wait = start.elapsed() < sys::LATE || self.quitting.is_some_and(|t| t.elapsed() < QUIT_WAIT);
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
        self.harness.signal(sys::SIGSTOP);
        self.leave()?;
        sys::write_out(TITLE_BACK.as_bytes())?;
        sys::pause();

        sys::write_out(TITLE_SAVE.as_bytes())?;
        self.enter()?;
        self.measure()?; // a janela pode ter mudado na pausa
        self.harness.signal(sys::SIGCONT);
        Ok(())
    }

    /// Lê o tamanho da janela e pede uma tela limpa.
    fn measure(&mut self) -> io::Result<()> {
        self.events.measuring();
        (self.size, self.stale, self.dirty) = (terminal::size()?, true, true);
        Ok(())
    }

    fn quit(&mut self) {
        if self.quitting.is_none() {
            self.quitting = Some(Instant::now());
            self.harness.signal(sys::SIGTERM);
        }
    }

    // ---- o lado: diff e terminal ----

    fn open(&self) -> Open {
        let min = if self.app.config.diff_side_by_side { SIDE } else { MIN_SIDE };
        Open {
            diff: self.diff.as_ref().map(|_| min),
            shell: self.shell_open,
            typing: matches!(self.typing, Pane::Shell(_)),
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
                self.diff_dir = diff.dir().to_path_buf();
                diff.close();
                (self.on_diff, self.dirty) = (false, true);
            }
            open => {
                self.diff = open.or_else(|| Diff::new(&self.diff_dir).ok());
                self.raise(false);
                if !self.layout().shows_diff() {
                    self.focus(Pane::Harness); // o terminal, com o teclado, cobria o diff
                }
            }
        }
    }

    /// Abre o campo que troca a pasta do diff.
    fn edit_diff_path(&mut self) {
        if !self.layout().shows_diff() {
            self.toggle_diff();
        }
        if self.layout().shows_diff() {
            self.open_pop(Pop::DiffPath(DiffPath::new(self.dir)));
        }
    }

    fn open_diff(&mut self, dir: &Path) {
        if let Ok(new) = Diff::new(dir) {
            if let Some(old) = self.diff.replace(new) {
                old.close();
            }
            (self.diff_dir, self.dirty) = (dir.to_path_buf(), true);
        }
    }

    /// Mostra os terminais. Se já estão à vista, esconde, sem fechar.
    fn toggle_shell(&mut self) {
        if !self.layout().shows_shell() {
            return self.show_shell();
        }
        self.focus(Pane::Harness);
        (self.shell_open, self.dirty) = (false, true);
    }

    /// Mostra os terminais e passa o teclado para o último usado. Na primeira vez, abre o shell.
    fn show_shell(&mut self) {
        self.raise(true);
        if self.shells.is_none() {
            let at = layout(self.size, Open { shell: true, typing: true, ..self.open() });
            // a mesma margem de uma coluna do `Place`
            let size = at.shell.map_or((1, 1), |r| (r.width.saturating_sub(1), r.height));
            self.shells = Term::open(sys::SHELL, self.dir, size, &self.modes).ok().map(Shells::new);
        }
        self.shell_open = self.shells.is_some();
        if self.shell_open {
            self.focus(self.active());
        }
    }

    /// Passa o teclado para o próximo terminal.
    fn next_shell(&mut self) {
        let shown = self.layout().shows_shell() && self.typing != Pane::Harness;
        match self.shells.as_ref().map(Shells::next) {
            Some(id) if shown => self.focus(Pane::Shell(id)),
            _ => self.show_shell(),
        }
    }

    /// Divide o espaço do terminal `id`. O novo abre na pasta em que ele está.
    fn split_shell(&mut self, id: Id, cut: Cut) {
        let dir = self.pane(Pane::Shell(id)).dir().unwrap_or_else(|| self.dir.to_path_buf());
        // o tamanho certo chega logo em seguida, pelo `fit`
        let Ok(term) = Term::open(sys::SHELL, &dir, self.pane(Pane::Shell(id)).size(), &self.modes) else { return };
        if let Some(shells) = &mut self.shells {
            let new = shells.split(id, cut, term);
            self.focus(Pane::Shell(new));
        }
        self.dirty = true;
    }

    /// Tira o terminal da tela. Devolve ele, para quem fecha pelo menu esperar ele terminar.
    fn end_shell(&mut self, id: Id) -> Option<Term> {
        let near = self.shells.as_mut()?.leave(id);
        if self.typing == Pane::Shell(id) {
            self.focus(near.map_or(Pane::Harness, Pane::Shell)); // antes de sair: desfaz os ajustes dele
        }
        let term = self.shells.as_mut()?.take(id);
        if near.is_none() {
            (self.shells, self.shell_open) = (None, false);
        }
        // as linhas mudaram de número, e nada pode ficar apontando para quem saiu
        if matches!(self.grab, Grab::Pane(Pane::Shell(_)) | Grab::Select(_) | Grab::Bar | Grab::Line(_)) {
            self.let_go();
        }
        if matches!(&self.pop, Some(Pop::Shell(menu)) if menu.id == id) {
            self.pop = None;
        }
        self.asked = self.asked.filter(|(pane, _)| *pane != Pane::Shell(id));
        (self.hover, self.dirty) = (Spot::None, true);
        term
    }

    fn close_shell(&mut self, id: Id) {
        if let Some(term) = self.end_shell(id) {
            term.signal(sys::SIGHUP);
            self.ending.push((term, Instant::now()));
        }
    }

    // ---- desenho ----

    fn draw(&mut self, out: &mut Screen) -> io::Result<()> {
        let at = self.layout();
        if matches!(self.pop, Some(Pop::DiffPath(_))) && !at.shows_diff() {
            self.pop = None; // a janela encolheu e o diff saiu da vista
        }
        self.hurry = false;
        self.running = self.hidden_busy(&at);
        let place = self.place(&at);
        // o terminal mostra o quadro inteiro de uma vez, se souber fazer isso
        out.backend_mut().write_all(set_mode(2026, true).as_bytes())?;
        if std::mem::take(&mut self.stale) {
            out.resize(Rect::new(0, 0, self.size.0, self.size.1))?;
        }
        out.draw(|f| {
            let t = &self.app.theme;
            let buf = f.buffer_mut();
            if let (true, Some(area), Some(diff)) = (at.shows_diff(), at.diff, &mut self.diff) {
                diff.draw(buf, t, Look::new(&self.app.config), area, self.hover == Spot::DiffPath);
            }
            if let Some(x) = at.split {
                draw_split(buf, t, x, at.harness, self.hover == Spot::Split || self.grab == Grab::Split);
            }
            if let Some(bar) = at.bar {
                draw_bar(buf, t, bar, self.hover == Spot::Bar || self.grab == Grab::Bar);
            }
            for (i, line) in place.lines.iter().enumerate() {
                let active = self.hover == Spot::Line(i) || self.grab == Grab::Line(i);
                match line.cut {
                    Cut::Side => draw_split(buf, t, line.rect.x, line.rect, active),
                    Cut::Below => draw_bar(buf, t, line.rect, active),
                }
            }
            for line in &place.lines {
                join(buf, line.rect, line.cut);
            }
            let mut cursor = None;
            let shells = self.shells.iter().flat_map(Shells::iter).map(|(id, term)| (Pane::Shell(id), term));
            for (pane, term) in std::iter::once((Pane::Harness, &self.harness)).chain(shells) {
                let area = match pane {
                    Pane::Harness => (!at.covered()).then_some(at.harness),
                    Pane::Shell(id) => place.pane(id),
                };
                let Some(area) = area else { continue };
                term.draw(buf, t, area);
                let Some(spot) = cursor_in(term.screen(), area) else { continue };
                if pane == self.typing && !self.on_diff {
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
            } else if let Some(Pop::Shell(menu)) = &self.pop {
                menu.draw(f, t);
            } else if let (Some(Pop::DiffPath(path)), Some(area)) = (&self.pop, at.diff) {
                path.draw(f, t, area);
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
        let shell = self.shell_open && self.shells.iter().flat_map(Shells::iter).any(|(_, term)| term.filter.sync);
        // o que a pessoa acabou de fazer não espera o quadro de um programa ficar pronto
        let wait = if !self.hurry && (self.harness.filter.sync || shell) { SYNC_WAIT } else { FRAME };
        self.dirty.then(|| self.drawn + wait)
    }

    /// O tamanho que cada programa deve ter agora. O que está escondido fica com o que tinha.
    fn wanted(&self, pane: Pane) -> Option<(u16, u16)> {
        let at = self.layout();
        let area = if pane == Pane::Harness { Some(at.harness) } else { self.area(&at, pane) };
        area.map(|r| (r.width, r.height))
    }

    /// Quando avisar um programa do tamanho novo.
    fn resize_at(&self, pane: Pane) -> Option<Instant> {
        let wait = if matches!(self.grab, Grab::Split | Grab::Bar | Grab::Line(_)) { RESIZE } else { Duration::ZERO };
        self.wanted(pane).and_then(|size| self.pane(pane).resize_at(size, wait))
    }

    /// O harness e todos os terminais.
    fn panes(&self) -> Vec<Pane> {
        std::iter::once(Pane::Harness).chain(self.shell_ids().into_iter().map(Pane::Shell)).collect()
    }

    /// Avisa os programas quando o espaço deles muda.
    fn fit(&mut self) {
        for pane in self.panes() {
            if self.resize_at(pane).is_some_and(|t| t <= Instant::now()) {
                if let Some(size) = self.wanted(pane) {
                    // o harness se redesenha sozinho; quem precisa é a saída que já passou no terminal
                    self.pane_mut(pane).resize(size, matches!(pane, Pane::Shell(_)));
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
            self.lend(self.menu.is_some() || self.pop.is_some());
            let ready = self.wait()?;
            let waiting = self.dirty;

            if ready.harness {
                self.read(Pane::Harness);
            }
            for id in ready.shells {
                self.read(Pane::Shell(id));
                if let Some(shell) = self.shells.as_ref().and_then(|s| s.get(id)).filter(|shell| shell.closed) {
                    shell.signal(sys::SIGHUP); // quase sempre já saiu. O aviso de que terminou vem por sinal
                }
            }
            if ready.diff && self.diff.as_mut().is_some_and(Diff::receive) {
                self.dirty = true;
            }
            if ready.signal || self.harness.closed {
                self.events.clear();
                if self.events.killed() {
                    self.quit();
                }
                // mesmo que o tamanho seja igual: ir e voltar depressa também estraga o que está na tela
                if self.events.resized() {
                    self.measure()?;
                }
                for id in self.shell_ids() {
                    match self.pane(Pane::Shell(id)).state() {
                        sys::State::Ended(_) => {
                            drop(self.end_shell(id));
                            sys::give_back(); // o histórico dele pode ter alguns megabytes
                        }
                        sys::State::Stopped => self.pane(Pane::Shell(id)).signal(sys::SIGCONT),
                        sys::State::Running => {}
                    }
                }
                match self.harness.state() {
                    sys::State::Ended(status) => {
                        self.drain();
                        return Ok(status);
                    }
                    sys::State::Stopped => self.suspend()?,
                    sys::State::Running if self.harness.closed => std::thread::sleep(Duration::from_millis(10)),
                    sys::State::Running => {}
                }
            }
            if ready.keys && self.menu.is_none() && self.pop.is_none() {
                self.read_keys()?;
            }
            // também quando o menu acabou de abrir ou a janela mudou: o crossterm guarda o aviso do
            // tamanho e, se uma tecla chega junto com ele, ela só aparece quando vier outra
            if self.menu.is_some() && (ready.keys || ready.signal) {
                self.menu_input()?;
            } else if self.pop.is_some() && (ready.keys || ready.signal) {
                self.pop_input()?;
            }
            // o que a tecla mudou no programa ainda vem; aqui é só o que mudou no devtator
            let ours = self.pop.is_some() || self.menu.is_some() || self.grab != Grab::None;
            self.hurry |= ready.keys && self.dirty && (ours || !waiting);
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
        if !self.ending.is_empty() {
            self.ending.retain(|(term, since)| {
                if since.elapsed() > QUIT_WAIT {
                    term.signal(sys::SIGKILL);
                }
                !matches!(term.state(), sys::State::Ended(_))
            });
            if self.ending.is_empty() {
                sys::give_back();
            }
        }
        if self.quitting.is_some_and(|t| t.elapsed() > QUIT_WAIT) {
            self.harness.signal(sys::SIGKILL);
        }
    }

    /// Espera teclas, saída dos programas, um sinal, o git ou a hora de fazer algo.
    /// Todo prazo daqui tem que sumir ou andar depois de atendido, senão o loop nunca dorme.
    fn wait(&mut self) -> io::Result<Ready> {
        let resize = self.panes().into_iter().filter_map(|pane| self.resize_at(pane)).min();
        let next = [
            self.draw_at(),
            resize,
            self.info_at,
            self.menu.as_ref().map(|m| m.blink + BLINK),
            self.diff.as_ref().and_then(Diff::next),
            (self.quitting.is_some() || !self.ending.is_empty()).then(|| Instant::now() + Duration::from_millis(200)),
        ];
        let wait = next.into_iter().flatten().min().map(|t| t.saturating_duration_since(Instant::now()));
        let ids = self.shell_ids();
        let shells = self.shells.iter().flat_map(Shells::iter).map(|(_, term)| term);
        let programs: Vec<_> = std::iter::once(&self.harness).chain(shells).map(Term::waits).collect();
        let woke = self.events.wait(wait, self.diff.as_ref().and_then(Diff::bell), &programs)?;
        for (pane, (_, write)) in self.panes().into_iter().zip(&woke.programs) {
            if *write {
                self.pane_mut(pane).flush();
            }
        }
        let read = |i: usize| woke.programs.get(i).is_some_and(|p| p.0);
        Ok(Ready {
            keys: woke.keys,
            signal: woke.signal,
            diff: woke.diff,
            harness: read(0),
            shells: ids.into_iter().enumerate().filter(|(i, _)| read(i + 1)).map(|(_, id)| id).collect(),
        })
    }

    // ---- teclado e mouse ----

    fn read_keys(&mut self) -> io::Result<()> {
        let Some(typed) = sys::read_tty() else {
            self.quit(); // o terminal fechou
            return Ok(());
        };
        if self.typing == Pane::Harness && typed == [CTRL_Z] && self.harness.reads_ctrl_z() {
            return self.suspend();
        }
        let mut bytes = std::mem::take(&mut self.partial);
        bytes.extend(typed);
        // com o teclado em quem perguntou, a resposta já chega no lugar certo
        let asker = self.asked.filter(|(pane, when)| *pane != self.typing && when.elapsed() < REPLY_WAIT);
        let (inputs, partial) = split_input(&bytes, asker.is_some());
        self.partial = partial;
        for input in inputs {
            match input {
                Input::Keys(keys) if self.diff_key(&keys) => {}
                Input::Keys(keys) => self.press(&keys),
                Input::Reply(bytes) => {
                    let term = self.pane_mut(asker.map_or(self.typing, |(pane, _)| pane));
                    term.push(&bytes);
                    term.flush();
                }
                Input::Menu => self.open_menu(),
                Input::Diff => self.toggle_diff(),
                Input::Shell => self.toggle_shell(),
                Input::Swap(_) if self.on_diff => self.focus(self.typing),
                Input::Swap(key) => match (self.typing, &self.shells) {
                    (Pane::Shell(_), _) => self.focus(Pane::Harness),
                    (Pane::Harness, Some(_)) => self.show_shell(),
                    (Pane::Harness, None) => self.press(key),
                },
                Input::Next(key) if self.shells.is_none() => self.press(key),
                Input::Next(_) => self.next_shell(),
                Input::ShellMenu(key) => match self.typing {
                    Pane::Harness => self.press(key),
                    Pane::Shell(id) => self.open_shell_menu(id, None),
                },
                Input::DiffPath => self.edit_diff_path(),
                Input::Mouse(b, x, y, up) => self.mouse(b, x, y, up),
            }
        }
        Ok(())
    }

    /// As teclas do diff, depois de um clique nele. Devolve false se elas são do programa.
    fn diff_key(&mut self, keys: &[u8]) -> bool {
        let Some(diff) = self.diff.as_mut().filter(|_| self.on_diff) else { return false };
        // sem nada selecionado o Ctrl+C também fica aqui: interromper o Claude ou um comando sem
        // querer seria pior
        if is_ctrl_c(keys) {
            if let Some(text) = diff.selected() {
                clipboard::copy(&text);
            }
            return true;
        }
        if diff.key(keys) {
            self.dirty = true;
            return true;
        }
        // o aviso de que a janela ganhou ou perdeu o foco não é uma tecla
        if keys != FOCUS_IN && keys != FOCUS_OUT {
            (self.on_diff, self.dirty) = (false, true);
        }
        false
    }

    /// Teclas para quem está com o teclado.
    fn press(&mut self, keys: &[u8]) {
        let shell = matches!(self.typing, Pane::Shell(_));
        let term = self.pane_mut(self.typing);
        // segurar a tecla manda várias de uma vez
        let erase = !keys.is_empty() && keys.iter().all(|k| *k == CTRL_BACKSPACE);
        // num programa aberto pelo shell (vim) a tecla é dele
        if erase && term.edits_line() && !(shell && term.busy()) {
            term.push(&if shell { sys::shell_erase_word() } else { ERASE_WORD }.repeat(keys.len()));
        } else {
            term.push(keys);
        }
        term.flush();
        let changed = term.look_back(0) | term.deselect();
        self.dirty |= changed;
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
            _ if inside(at.diff) => match &self.diff {
                Some(diff) if diff.on_path(x, y) => Spot::DiffPath,
                _ => Spot::Diff,
            },
            _ if inside(at.shell) => {
                let place = self.place(at);
                let line = place.line_at(here, press).map(Spot::Line);
                line.or(place.at(here).map(|id| Spot::Pane(Pane::Shell(id)))).unwrap_or(Spot::None)
            }
            _ if inside(self.area(at, Pane::Harness)) => Spot::Pane(Pane::Harness),
            _ => Spot::None,
        }
    }

    fn mouse(&mut self, b: u16, x: u16, y: u16, up: bool) {
        let at = self.layout();
        let (moving, wheel) = (b & 32 != 0, b & 64 != 0);
        let press = !moving && !wheel && !up && b & 3 == 0;
        if moving && b & 3 == 3 {
            self.let_go(); // andou sem botão: o aviso de que soltou se perdeu
        }

        match self.grab {
            Grab::Pane(pane) => {
                self.pane_mouse(&at, pane, b, x, y, up);
                if up {
                    self.grab = Grab::None;
                }
                return;
            }
            Grab::Select(id) => {
                if up && !wheel {
                    self.let_go();
                } else if let Some(area) = self.area(&at, Pane::Shell(id)) {
                    self.pane_mut(Pane::Shell(id)).extend(area, x, y);
                }
                self.dirty = true;
                return;
            }
            Grab::Code => {
                if up && !wheel {
                    self.let_go();
                } else if let Some(diff) = &mut self.diff {
                    if wheel {
                        diff.wheel(x, y, b & 1 == 1);
                    }
                    diff.extend(x, y);
                }
                self.dirty = true;
                return;
            }
            Grab::None => {}
            grab => {
                match grab {
                    _ if up => self.grab = Grab::None,
                    Grab::Split => self.split = x as f32 / self.size.0.max(1) as f32,
                    Grab::Bar => self.drag_bar(&at, y),
                    Grab::Line(i) => {
                        let line = self.place(&at).lines.get(i).copied();
                        if let (Some(line), Some(shells)) = (line, &mut self.shells) {
                            shells.drag(i, line.at(x, y));
                        }
                    }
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
        if let Spot::Pane(Pane::Shell(id)) = spot {
            let here = Position::new(x, y);
            if !moving && !wheel && !up && b & 3 == 2 {
                self.focus(Pane::Shell(id));
                return self.open_shell_menu(id, Some(here));
            }
            // num programa que usa o mouse, só com o Ctrl
            let ours = !self.pane(Pane::Shell(id)).uses_mouse() || b & 16 != 0;
            if let (true, Some(area)) = (press && ours, self.area(&at, Pane::Shell(id))) {
                let clicks = self.tap(here);
                self.focus(Pane::Shell(id));
                self.pane_mut(Pane::Shell(id)).select(area, x, y, clicks);
                (self.grab, self.dirty) = (Grab::Select(id), true);
                return;
            }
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
                Spot::Line(i) => {
                    self.grab = Grab::Line(i);
                    if let (true, Some(shells)) = (double, &mut self.shells) {
                        shells.halve(i);
                    }
                }
                Spot::DiffPath => self.edit_diff_path(),
                Spot::Diff => {
                    self.on_diff = true;
                    let clicks = self.tap(Position::new(x, y));
                    if let Some(diff) = &mut self.diff {
                        if diff.click(x, y) {
                            self.grab = Grab::Scroll;
                        } else if diff.select(x, y, clicks) {
                            self.grab = Grab::Code;
                        }
                    }
                }
                Spot::Pane(_) | Spot::None => {}
            }
        } else if let (true, Spot::Diff | Spot::DiffPath, Some(diff)) = (wheel, spot, &mut self.diff) {
            diff.wheel(x, y, b & 1 == 1);
            self.dirty = true;
        }
    }

    /// Quantos cliques seguidos já foram no mesmo lugar, de 1 a 3.
    fn tap(&mut self, here: Position) -> u8 {
        let again = self.taps.0 == here && self.taps.2.elapsed() < DOUBLE;
        self.taps = (here, if again { self.taps.1 % 3 + 1 } else { 1 }, Instant::now());
        self.taps.1
    }

    /// O botão soltou, ou não importa mais. O que estava selecionado é copiado.
    fn let_go(&mut self) {
        let text = match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::Select(id) => self.shells.as_mut().and_then(|s| s.get_mut(id)).and_then(Term::release),
            Grab::Code => self.diff.as_ref().and_then(Diff::selected),
            _ => return,
        };
        self.dirty = true;
        if let Some(text) = text {
            clipboard::copy(&text);
        }
    }

    fn pane_mouse(&mut self, at: &Layout, pane: Pane, b: u16, x: u16, y: u16, up: bool) {
        let Some(area) = self.area(at, pane) else { return };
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
            self.focus(self.active());
        } else if self.bar >= 1.0 {
            self.focus(Pane::Harness);
        }
    }

    // ---- o menu ----

    /// Passa o teclado para o menu, que lê as teclas pelo crossterm, ou devolve para o programa.
    fn lend(&mut self, menu: bool) {
        let lent = menu && sys::PLAIN_KEYS;
        if lent != self.lent {
            let filter = &self.pane(self.typing).filter;
            let out = if lent { filter.undo() } else { filter.apply() };
            drop(sys::write_out(&out)); // se o terminal fechou, o loop percebe
            self.lent = lent;
        }
        sys::keyboard(if menu { Keyboard::Mouse } else { Keyboard::Bytes });
    }

    /// Abre o menu por cima. O harness continua trabalhando atrás dele.
    fn open_menu(&mut self) {
        self.menu = Some(OpenMenu { menu: Menu::new(), eye: true, blink: Instant::now() });
        // com o menu aberto, quem recebe o mouse é ele, inclusive o aviso de que o botão soltou
        self.let_go();
        (self.hover, self.dirty) = (Spot::None, true);
    }

    fn open_pop(&mut self, pop: Pop) {
        self.let_go();
        (self.pop, self.hover, self.dirty) = (Some(pop), Spot::None, true);
    }

    /// Abre o menu do terminal `id` em `at` ou, pelo teclado, junto do cursor dele.
    fn open_shell_menu(&mut self, id: Id, at: Option<Position>) {
        let layout = self.layout();
        let (Some(shells), Some(whole), Some(area)) = (&self.shells, layout.shell, self.area(&layout, Pane::Shell(id)))
        else {
            return;
        };
        let term = self.pane(Pane::Shell(id));
        let at = at.or_else(|| cursor_in(term.screen(), area)).unwrap_or(area.as_position());
        let on = |item| match item {
            Item::Copy => term.has_selection(),
            Item::Paste => clipboard::can_read(),
            Item::Split(cut) => shells.can_split(id, cut, whole),
            Item::Zoom => shells.len() > 1,
            Item::Close => true,
        };
        let menu = ShellMenu::new(id, at, on, shells.zoom, term.busy());
        self.open_pop(Pop::Shell(menu));
    }

    fn pick(&mut self, id: Id, item: Item) {
        let term = self.pane_mut(Pane::Shell(id));
        match item {
            Item::Copy => {
                if let Some(text) = term.selected() {
                    clipboard::copy(&text);
                }
            }
            Item::Paste => {
                if let Some(text) = clipboard::read() {
                    let bytes = clipboard::as_typed(&text, term.screen().bracketed_paste());
                    self.press(&bytes);
                }
            }
            Item::Split(cut) => self.split_shell(id, cut),
            Item::Zoom => {
                if let Some(shells) = &mut self.shells {
                    shells.zoom = !shells.zoom;
                }
            }
            Item::Close => self.close_shell(id),
        }
    }

    /// Teclado e mouse do que está aberto por cima.
    fn pop_input(&mut self) -> io::Result<()> {
        // com zero, o `use-dev-tty` do crossterm nem olha o teclado
        while self.pop.is_some() && event::poll(Duration::from_millis(1))? {
            let event = sys::read_event()?;
            let diff = self.layout().diff.unwrap_or_default();
            self.dirty = true;
            match (&mut self.pop, event) {
                (Some(Pop::Shell(menu)), event) => {
                    let answer = match event {
                        Event::Key(key) if key.kind == KeyEventKind::Press => menu.key(key),
                        Event::Mouse(ev) => menu.mouse(ev, Rect::new(0, 0, self.size.0, self.size.1)),
                        _ => continue,
                    };
                    let id = menu.id;
                    match answer {
                        shell_menu::Answer::None => {}
                        shell_menu::Answer::Back => self.pop = None,
                        shell_menu::Answer::Pick(item) => {
                            self.pop = None;
                            self.pick(id, item);
                        }
                    }
                }
                (Some(Pop::DiffPath(path)), event) => {
                    let answer = match event {
                        Event::Key(key) if key.kind == KeyEventKind::Press => path.key(key),
                        Event::Mouse(ev) => path.mouse(ev, diff),
                        Event::Paste(text) => {
                            path.paste(&text);
                            continue;
                        }
                        _ => continue,
                    };
                    match answer {
                        diff_path::Answer::None => {}
                        diff_path::Answer::Back => self.pop = None,
                        diff_path::Answer::Open(dir) => {
                            self.pop = None;
                            self.open_diff(&dir);
                        }
                    }
                }
                (None, _) => {}
            }
        }
        Ok(())
    }

    fn menu_input(&mut self) -> io::Result<()> {
        let menu_button = buttons(self.size.0, self.running)[0];
        // com zero, o `use-dev-tty` do crossterm nem olha o teclado
        while event::poll(Duration::from_millis(1))? {
            let Some(open) = &mut self.menu else { break };
            let answer = match sys::read_event()? {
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
    shells: Vec<Id>,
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
    join(buf, bar, Cut::Below);
}

/// Emenda as pontas de uma linha com as que ela encosta.
fn join(buf: &mut Buffer, line: Rect, cut: Cut) {
    let (before, after) = match cut {
        Cut::Side => ((line.x, line.y.wrapping_sub(1)), (line.x, line.bottom())),
        Cut::Below => ((line.x.wrapping_sub(1), line.y), (line.right(), line.y)),
    };
    for (at, first) in [(before, true), (after, false)] {
        let Some(cell) = buf.cell_mut(at) else { continue };
        let joint = match (cut, cell.symbol(), first) {
            (Cut::Below, "│", true) => "├",
            (Cut::Below, "┃", true) => "┠",
            (Cut::Below, "│", false) => "┤",
            (Cut::Below, "┃", false) => "┨",
            (Cut::Below, "┤", true) | (Cut::Below, "├", false) => "┼",
            (Cut::Side, "─", true) => "┬",
            (Cut::Side, "━", true) => "┯",
            (Cut::Side, "─", false) => "┴",
            (Cut::Side, "━", false) => "┷",
            (Cut::Side, "┴", true) | (Cut::Side, "┬", false) => "┼",
            _ => continue,
        };
        cell.set_symbol(joint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Open = Open { diff: None, shell: false, typing: false, shell_last: false, split: HALF, bar: HALF };
    const DIFF: Open = Open { diff: Some(MIN_SIDE), ..NOTHING };
    const BOTH: Open = Open { shell: true, typing: true, ..DIFF };

    /// No diff ele copia. Se passasse para o Claude, o segundo fecharia a sessão.
    #[test]
    fn ctrl_c_nos_dois_protocolos() {
        for yes in ["\x03", "\x03\x03", "\x1b[99;5u", "\x1b[99;5u\x1b[99;5u", "\x1b[99;133u", "\x1b[99;5:1u", "\x1b[1089::99;5u"] {
            assert!(is_ctrl_c(yes.as_bytes()), "{yes:?}");
        }
        for no in ["c", "\x03c", "\x1b[99u", "\x1b[99;6u", "\x1b[99;1u", "\x1b[118;5u", "\x1b[A", "\x1b[I", "\x1b[99;5", "u"] {
            assert!(!is_ctrl_c(no.as_bytes()), "{no:?}");
        }
    }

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
        let new = split_input(b"\x1b[17~\x1b[1;2R\x1b[13;2~\x1b[15;2~", true).0;
        assert_eq!(new, [Input::ShellMenu(F6[0]), Input::DiffPath, Input::DiffPath, Input::Next(SHIFT_F5[0])]);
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
