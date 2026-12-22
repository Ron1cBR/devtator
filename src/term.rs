//! Um programa rodando num pseudo-terminal, desenhado num emulador na memória. O harness e o
//! terminal da sessão são dois destes.

use std::fs::File;
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

use crate::filter::{Filter, Part};
use crate::letters::row_mut;
use crate::pty;

/// Linhas guardadas de um programa que não usa a tela inteira. Os outros rolam sozinhos.
pub const HISTORY: usize = 2000;
/// Linhas que cada passo da roda anda.
const STEP: usize = 3;

/// O que aconteceu numa leitura.
#[derive(Default, Clone, Copy)]
pub struct Heard {
    pub changed: bool,
    /// Fez uma pergunta ao terminal: a resposta vai chegar pelo teclado.
    pub asked: bool,
}

pub struct Term {
    pub pid: i32,
    master: File,
    pub filter: Filter,
    emulator: vt100::Parser,
    /// Teclas que o programa ainda não leu.
    typed: Vec<u8>,
    resized: Instant,
    /// Ninguém mais usa o pseudo-terminal.
    pub closed: bool,
}

impl Term {
    /// `modes`: os ajustes do terminal de verdade antes de a sessão mudar eles.
    pub fn open(cmd: &str, dir: &Path, (cols, rows): (u16, u16), modes: &libc::termios) -> io::Result<Self> {
        let (cols, rows) = (at_least_one(cols), at_least_one(rows));
        let (master, pid) = pty::spawn(cmd, dir, cols.get(), rows.get(), modes)?;
        Ok(Self {
            pid,
            master,
            filter: Filter::new(),
            emulator: vt100::Parser::new(rows, cols, HISTORY),
            typed: Vec::new(),
            resized: Instant::now(),
            closed: false,
        })
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.emulator.screen()
    }

    /// O que o loop espera: a saída do programa e, se há teclas na fila, a vez de mandar.
    pub fn waits(&self) -> libc::pollfd {
        let write = if self.typed.is_empty() { 0 } else { libc::POLLOUT };
        let fd = if self.closed { -1 } else { self.master.as_raw_fd() };
        libc::pollfd { fd, events: libc::POLLIN | write, revents: 0 }
    }

    pub fn state(&self) -> pty::State {
        pty::state(self.pid)
    }

    pub fn signal(&self, signal: i32) {
        pty::send(self.pid, signal);
    }

    pub fn busy(&self) -> bool {
        pty::busy(&self.master, self.pid)
    }

    pub fn reads_ctrl_z(&self) -> bool {
        pty::reads_ctrl_z(&self.master)
    }

    // ---- tamanho ----

    /// Quando mudar para `size`, esperando `wait` desde a última vez. None se já está assim: um
    /// prazo sem nada a fazer acordaria o loop sem parar.
    pub fn resize_at(&self, size: (u16, u16), wait: Duration) -> Option<Instant> {
        let wanted = (at_least_one(size.1), at_least_one(size.0));
        (self.screen().size() != wanted).then(|| self.resized + wait)
    }

    pub fn resize(&mut self, (cols, rows): (u16, u16)) {
        let (cols, rows) = (at_least_one(cols), at_least_one(rows));
        self.emulator.set_size(rows, cols);
        pty::resize(&self.master, cols.get(), rows.get());
        self.resized = Instant::now();
    }

    // ---- entrada ----

    /// Põe na fila. Quem manda é o `flush`.
    pub fn push(&mut self, bytes: &[u8]) {
        self.typed.extend_from_slice(bytes);
    }

    pub fn flush(&mut self) {
        while !self.typed.is_empty() {
            match self.master.write(&self.typed) {
                Ok(n) if n > 0 => drop(self.typed.drain(..n)),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // cheio: tenta de novo quando o programa ler; fechado: o loop percebe pela leitura
                _ => break,
            }
        }
    }

    /// Mostra o histórico `rows` linhas acima. Devolve se a tela mudou.
    pub fn look_back(&mut self, rows: usize) -> bool {
        let before = self.screen().scrollback();
        if before != rows {
            self.emulator.screen_mut().set_scrollback(rows);
        }
        self.screen().scrollback() != before
    }

    /// Mouse em cima do programa: repassa do jeito que ele pediu. Se ele não usa o mouse, a roda
    /// rola o histórico, ou vira setas se ele usa a tela inteira. Devolve se a tela mudou.
    pub fn mouse(&mut self, area: Rect, b: u16, x: u16, y: u16, up: bool) -> bool {
        let x = x.clamp(area.x, area.right().saturating_sub(1).max(area.x)) - area.x;
        let y = y.clamp(area.y, area.bottom().saturating_sub(1).max(area.y)) - area.y;
        let screen = self.emulator.screen();
        let mode = screen.mouse_protocol_mode();
        if mode != MouseProtocolMode::None {
            self.typed.extend(mouse_bytes(mode, screen.mouse_protocol_encoding(), b, x, y, up));
        } else if b & 64 != 0 {
            let down = b & 1 == 1;
            if !screen.alternate_screen() {
                let now = screen.scrollback();
                return self.look_back(if down { now.saturating_sub(STEP) } else { now + STEP });
            }
            let key: &[u8] = match (screen.application_cursor(), down) {
                (true, true) => b"\x1bOB",
                (true, false) => b"\x1bOA",
                (false, true) => b"\x1b[B",
                (false, false) => b"\x1b[A",
            };
            self.typed.extend(key.repeat(STEP));
        }
        false
    }

    // ---- saída ----

    /// Lê tudo o que o programa já escreveu, por no máximo `limit`. `typing`: o teclado é dele, então
    /// os ajustes que ele pede valem já. Senão, ficam guardados no filtro.
    pub fn read(&mut self, typing: bool, limit: Duration) -> Heard {
        let start = Instant::now();
        let mut buf = [0; 1 << 16];
        let mut heard = Heard::default();
        loop {
            match self.master.read(&mut buf) {
                Ok(0) => self.closed = true,
                Ok(n) => {
                    heard.changed = true;
                    let (emulator, typed) = (&mut self.emulator, &mut self.typed);
                    // melhor esforço: se o terminal fechou, o loop percebe pelo teclado
                    self.filter.feed(&buf[..n], &mut |part| match part {
                        Part::Screen(bytes) => emulator.process(bytes),
                        Part::Terminal(bytes) => drop(pty::write_out(bytes)),
                        Part::Setting(bytes) => {
                            if typing {
                                drop(pty::write_out(bytes));
                            }
                        }
                        Part::Question(bytes) => {
                            heard.asked = true;
                            drop(pty::write_out(bytes));
                        }
                        Part::AskCursor => {
                            let (y, x) = emulator.screen().cursor_position();
                            typed.extend(format!("\x1b[{};{}R", y + 1, x + 1).bytes());
                        }
                        Part::AskSync => typed.extend(b"\x1b[?2026;2$y"),
                    });
                    if start.elapsed() < limit {
                        continue;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => self.closed = true, // EIO: ninguém mais usa o pseudo-terminal
            }
            break;
        }
        self.flush();
        heard
    }

    /// O que ficou na tela normal, com o histórico. Vazio se o programa usava a tela inteira e saiu
    /// sem deixar nada.
    pub fn rest(&mut self) -> String {
        self.emulator.process(b"\x1b[?47l");
        let mut text = String::new();
        let range = vt100::capture::BasicFormattedCaptureRange::Full(&mut Default::default());
        match self.screen().write_contents_formatted_basic(&mut text, range) {
            Ok(()) => text.trim_end().to_string(),
            Err(_) => String::new(),
        }
    }

    /// Copia a tela para `area`, que ainda está em branco.
    pub fn draw(&self, buf: &mut Buffer, area: Rect) {
        copy_screen(self.screen(), buf, area);
    }
}

/// O emulador não aceita tamanho zero (alguns terminais respondem 0x0 ao abrir).
fn at_least_one(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN)
}

/// O aviso de mouse como o programa pediu, já na coluna e linha dele. Vazio se ele não pediu.
fn mouse_bytes(mode: MouseProtocolMode, encoding: MouseProtocolEncoding, b: u16, x: u16, y: u16, up: bool) -> Vec<u8> {
    let (moving, free) = (b & 32 != 0, b & 3 == 3);
    let wanted = match mode {
        MouseProtocolMode::None => false,
        MouseProtocolMode::Press => !moving && !up,
        MouseProtocolMode::PressRelease => !moving,
        MouseProtocolMode::ButtonMotion => !moving || !free,
        MouseProtocolMode::AnyMotion => true,
    };
    if !wanted {
        return Vec::new();
    }
    if encoding == MouseProtocolEncoding::Sgr {
        return format!("\x1b[<{b};{};{}{}", x + 1, y + 1, if up { 'm' } else { 'M' }).into_bytes();
    }
    let b = if up { b & !3 | 3 } else { b };
    match (u8::try_from(b + 32), u8::try_from(x + 33), u8::try_from(y + 33)) {
        (Ok(b), Ok(x), Ok(y)) => vec![0x1b, b'[', b'M', b, x, y],
        _ => Vec::new(), // longe demais para a forma antiga
    }
}

fn copy_screen(screen: &vt100::Screen, buf: &mut Buffer, area: Rect) {
    let color = |c: vt100::Color| match c {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    };
    let area = area.intersection(buf.area);
    for y in 0..area.height {
        let cells = row_mut(buf, area.x, area.y + y, area.width);
        for (x, out) in (0..area.width).zip(cells) {
            let Some(cell) = screen.cell(y, x) else { break };
            // o quadro começa em branco, então espaço não precisa ser escrito
            let text = cell.contents();
            let fits = !cell.is_wide() || x + 1 < area.width; // letra larga na última coluna invadiria a divisão
            if !text.is_empty() && text != " " && fits {
                out.set_symbol(text);
            }
            (out.fg, out.bg) = (color(cell.fgcolor()), color(cell.bgcolor()));
            let mut set = |on: bool, flag: Modifier| {
                if on {
                    out.modifier |= flag;
                }
            };
            set(cell.bold(), Modifier::BOLD);
            set(cell.dim(), Modifier::DIM);
            set(cell.italic(), Modifier::ITALIC);
            set(cell.underline(), Modifier::UNDERLINED);
            set(cell.inverse(), Modifier::REVERSED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_do_jeito_que_o_programa_pediu() {
        use MouseProtocolEncoding::{Default as Old, Sgr};
        use MouseProtocolMode::*;
        assert!(mouse_bytes(None, Sgr, 0, 1, 1, false).is_empty());
        assert_eq!(mouse_bytes(AnyMotion, Sgr, 35, 4, 2, false), b"\x1b[<35;5;3M");
        assert!(mouse_bytes(ButtonMotion, Sgr, 35, 4, 2, false).is_empty()); // sem botão apertado
        assert_eq!(mouse_bytes(ButtonMotion, Sgr, 32, 4, 2, false), b"\x1b[<32;5;3M");
        assert!(mouse_bytes(PressRelease, Sgr, 32, 4, 2, false).is_empty());
        assert_eq!(mouse_bytes(PressRelease, Old, 0, 0, 0, true), b"\x1b[M#!!");
        assert!(mouse_bytes(PressRelease, Old, 0, 300, 0, false).is_empty());
    }

    /// Dividir o lado com o diff encolhe o terminal: a linha do cursor não pode sumir, e o que subiu
    /// tem que voltar.
    #[test]
    fn encolher_e_crescer_nao_perde_nada() {
        let mut e = vt100::Parser::new(at_least_one(20), at_least_one(30), HISTORY);
        (0..15).for_each(|i| e.process(format!("linha {i}\r\n").as_bytes()));
        e.process(b"$ ");
        let whole = e.screen().contents();
        e.set_size(at_least_one(6), at_least_one(30));
        assert_eq!(e.screen().cursor_position(), (5, 2));
        let left = e.screen().contents();
        assert!(left.starts_with("linha 10") && left.trim_end().ends_with('$'), "{left:?}");
        e.set_size(at_least_one(20), at_least_one(30));
        assert_eq!(e.screen().contents(), whole);
    }

    /// `cargo test --release mede -- --ignored --nocapture`
    #[test]
    #[ignore = "só mede"]
    fn mede_a_copia() {
        let mut e = vt100::Parser::new(at_least_one(44), at_least_one(90), HISTORY);
        for i in 0..44 {
            e.process(format!("\x1b[{};1H\x1b[38;2;{i};90;200mlinha {i} \x1b[1m{}", i + 1, "texto ".repeat(12)).as_bytes());
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 180, 45));
        let start = Instant::now();
        (0..2000).for_each(|_| copy_screen(e.screen(), &mut buf, Rect::new(0, 1, 90, 44)));
        println!("copiar a tela de um programa {:9.1} µs", start.elapsed().as_secs_f64() * 1e6 / 2000.0);
    }
}
