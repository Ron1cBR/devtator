//! Um programa rodando num pseudo-terminal, desenhado num emulador na memória. O harness e o
//! terminal da sessão são dois destes.

use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

use crate::filter::{Filter, Part};
use crate::letters::row_mut;
use crate::sys;
use crate::theme::Theme;

/// Linhas guardadas de um programa que não usa a tela inteira. Os outros rolam sozinhos.
pub const HISTORY: usize = 2000;
/// Linhas que cada passo da roda anda.
const STEP: usize = 3;
/// O que faz parte de uma palavra nos dois cliques, além de letras e números. Pega caminhos e links.
const WORD: &str = "-_./~:@%+=?&#";

/// O que aconteceu numa leitura.
#[derive(Default, Clone, Copy)]
pub struct Heard {
    pub changed: bool,
    /// Fez uma pergunta ao terminal: a resposta vai chegar pelo teclado.
    pub asked: bool,
}

/// Uma célula, com a linha contada a partir do topo da tela: no histórico ela é negativa. Assim rolar
/// não muda a seleção.
type Cell = (i32, u16);

/// O texto selecionado: o pedaço onde começou e o pedaço onde o mouse está. Os dois com as pontas
/// incluídas.
struct Selection {
    from: (Cell, Cell),
    to: (Cell, Cell),
    clicks: u8,
    /// Um clique sozinho não seleciona a letra de baixo dele.
    empty: bool,
    /// O botão ainda está apertado.
    held: bool,
}

impl Selection {
    fn range(&self) -> Option<(Cell, Cell)> {
        (!self.empty).then(|| (self.from.0.min(self.to.0), self.from.1.max(self.to.1)))
    }
}

pub struct Term {
    program: sys::Program,
    pub filter: Filter,
    emulator: vt100::Parser,
    /// Teclas que o programa ainda não leu.
    typed: Vec<u8>,
    resized: Instant,
    selection: Option<Selection>,
    /// Ninguém mais usa o pseudo-terminal.
    pub closed: bool,
}

impl Term {
    /// `modes`: os ajustes do terminal de verdade antes de a sessão mudar eles.
    pub fn open(cmd: &str, dir: &Path, (cols, rows): (u16, u16), modes: &sys::Modes) -> io::Result<Self> {
        let (cols, rows) = (at_least_one(cols), at_least_one(rows));
        Ok(Self {
            program: sys::Program::open(cmd, dir, (cols.get(), rows.get()), modes)?,
            filter: Filter::new(),
            emulator: vt100::Parser::new(rows, cols, HISTORY),
            typed: Vec::new(),
            resized: Instant::now(),
            selection: None,
            closed: false,
        })
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.emulator.screen()
    }

    /// O que o loop espera: a saída do programa e, se há teclas na fila, a vez de mandar.
    pub fn waits(&self) -> sys::Wait {
        // no meio de uma seleção a saída espera, para o texto não correr embaixo do mouse
        if self.closed || self.selecting() { sys::NOTHING } else { self.program.waits(!self.typed.is_empty()) }
    }

    pub fn state(&self) -> sys::State {
        self.program.state()
    }

    pub fn signal(&self, signal: i32) {
        self.program.signal(signal);
    }

    pub fn busy(&self) -> bool {
        self.program.busy()
    }

    pub fn edits_line(&self) -> bool {
        self.program.edits_line()
    }

    pub fn reads_ctrl_z(&self) -> bool {
        self.program.reads_ctrl_z()
    }

    /// A pasta em que o shell está agora.
    pub fn dir(&self) -> Option<PathBuf> {
        self.program.dir().filter(|dir| dir.is_dir())
    }

    // ---- tamanho ----

    /// Quando mudar para `size`, esperando `wait` desde a última vez. None se já está assim: um
    /// prazo sem nada a fazer acordaria o loop sem parar.
    pub fn resize_at(&self, size: (u16, u16), wait: Duration) -> Option<Instant> {
        let wanted = (at_least_one(size.1), at_least_one(size.0));
        (self.screen().size() != wanted).then(|| self.resized + wait)
    }

    /// (colunas, linhas)
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.screen().size();
        (cols.get(), rows.get())
    }

    /// `reflow`: as linhas quebradas pela largura são quebradas de novo, na largura nova.
    pub fn resize(&mut self, (cols, rows): (u16, u16), reflow: bool) {
        let (cols, rows) = (at_least_one(cols), at_least_one(rows));
        // ponytail: com um programa de tela inteira aberto (vim, btop), o que está atrás dele não é
        // refeito, porque o emulador só mostra a tela da frente
        if reflow && cols != self.screen().size().1 && !self.screen().alternate_screen() {
            self.look_back(0);
            let mut new = rewrap(self.emulator.screen_mut(), rows, cols, sys::REDRAWS_TOP);
            // só a tela: o emulador pode estar no meio de uma letra
            std::mem::swap(self.emulator.screen_mut(), new.screen_mut());
        } else {
            let row = self.screen().cursor_position().0;
            self.emulator.set_size(rows, cols);
            let pulled = self.screen().cursor_position().0.saturating_sub(row);
            if sys::REDRAWS_TOP && pulled > 0 {
                push_back(self.emulator.screen_mut(), pulled);
            }
        }
        self.program.resize(cols.get(), rows.get());
        self.resized = Instant::now();
        self.selection = None;
    }

    // ---- entrada ----

    /// Põe na fila. Quem manda é o `flush`.
    pub fn push(&mut self, bytes: &[u8]) {
        self.typed.extend_from_slice(bytes);
    }

    pub fn flush(&mut self) {
        while !self.typed.is_empty() {
            match self.program.write(&self.typed) {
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

    // ---- seleção ----

    pub fn uses_mouse(&self) -> bool {
        self.screen().mouse_protocol_mode() != MouseProtocolMode::None
    }

    pub fn selecting(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| s.held)
    }

    /// Começa a selecionar em (x, y): por letra, por palavra (2 cliques) ou por linha (3).
    pub fn select(&mut self, area: Rect, x: u16, y: u16, clicks: u8) {
        let from = self.piece(area, x, y, clicks);
        self.selection = Some(Selection { from, to: from, clicks, empty: clicks == 1, held: true });
    }

    /// Leva a seleção até (x, y). Fora da área, em cima ou embaixo, rola o histórico.
    pub fn extend(&mut self, area: Rect, x: u16, y: u16) {
        let Some(clicks) = self.selection.as_ref().filter(|s| s.held).map(|s| s.clicks) else { return };
        let now = self.screen().scrollback();
        if y < area.y {
            self.look_back(now + 1);
        } else if y >= area.bottom() {
            self.look_back(now.saturating_sub(1));
        }
        let to = self.piece(area, x, y, clicks);
        if let Some(selection) = &mut self.selection {
            selection.to = to;
            selection.empty &= to == selection.from;
        }
    }

    /// O botão soltou. Devolve o que ficou selecionado.
    pub fn release(&mut self) -> Option<String> {
        self.selection.as_mut()?.held = false;
        let text = self.selected();
        if text.is_none() {
            self.selection = None;
        }
        text
    }

    /// Tira o destaque. Devolve se havia um.
    pub fn deselect(&mut self) -> bool {
        self.selection.take().is_some_and(|s| !s.empty)
    }

    pub fn has_selection(&self) -> bool {
        self.selection.as_ref().is_some_and(|s| !s.empty)
    }

    /// O texto selecionado. Uma linha quebrada só pela largura volta inteira.
    pub fn selected(&mut self) -> Option<String> {
        let ((mut row, mut col), end) = self.selection.as_ref()?.range()?;
        let (rows, cols) = self.screen().size();
        let (last_row, cols) = (rows.get() as i32 - 1, cols.get());
        let before = self.screen().scrollback();
        let mut text = String::new();
        // o emulador só lê o que está à vista: a seleção pode ser maior que a tela
        loop {
            self.look_back(row.min(0).unsigned_abs() as usize);
            let up = self.screen().scrollback() as i32;
            let last = end.0.min(last_row - up);
            if row + up < 0 || last < row {
                break; // o histórico encolheu
            }
            let stop = if last == end.0 { end.1 + 1 } else { cols };
            let (top, bottom) = ((row + up) as u16, (last + up) as u16);
            text += &self.screen().contents_between(top, col, bottom, stop);
            if last == end.0 {
                break;
            }
            if !self.screen().row_wrapped(bottom) {
                text.push('\n');
            }
            (row, col) = (last + 1, 0);
        }
        self.look_back(before);
        Some(text).filter(|text| !text.trim().is_empty())
    }

    /// A letra, a palavra ou a linha em (x, y).
    fn piece(&self, area: Rect, x: u16, y: u16, clicks: u8) -> (Cell, Cell) {
        let screen = self.screen();
        let (rows, cols) = (screen.size().0.get(), screen.size().1.get());
        let y = y.clamp(area.y, area.bottom().saturating_sub(1).max(area.y)) - area.y;
        let x = x.clamp(area.x, area.right().saturating_sub(1).max(area.x)) - area.x;
        let here = (y.min(rows - 1), x.min(cols - 1));
        let part = |(y, x): (u16, u16)| match clicks {
            1 => false,
            2 => screen.cell(y, x).is_some_and(|cell| {
                cell.is_wide_continuation() || cell.contents().chars().any(in_word)
            }),
            _ => true,
        };
        let (mut start, mut end) = (here, here);
        if part(here) {
            // passa de uma linha para a outra se ela só foi quebrada pela largura
            let back = |(y, x): (u16, u16)| match x {
                0 => (y > 0 && screen.row_wrapped(y - 1)).then(|| (y - 1, cols - 1)),
                _ => Some((y, x - 1)),
            };
            let on = |(y, x): (u16, u16)| match x + 1 == cols {
                true => (y + 1 < rows && screen.row_wrapped(y)).then_some((y + 1, 0)),
                false => Some((y, x + 1)),
            };
            while let Some(next) = back(start).filter(|at| part(*at)) {
                start = next;
            }
            while let Some(next) = on(end).filter(|at| part(*at)) {
                end = next;
            }
        }
        let up = screen.scrollback() as i32;
        ((start.0 as i32 - up, start.1), (end.0 as i32 - up, end.1))
    }

    // ---- saída ----

    /// Lê tudo o que o programa já escreveu, por no máximo `limit`. `typing`: o teclado é dele, então
    /// os ajustes que ele pede valem já. Senão, ficam guardados no filtro.
    pub fn read(&mut self, typing: bool, limit: Duration) -> Heard {
        let start = Instant::now();
        let mut buf = [0; 1 << 16];
        let mut heard = Heard::default();
        loop {
            match self.program.read(&mut buf) {
                Ok(0) => self.closed = true,
                Ok(n) => {
                    heard.changed = true;
                    self.selection = None; // o texto saiu do lugar
                    let (emulator, typed) = (&mut self.emulator, &mut self.typed);
                    // melhor esforço: se o terminal fechou, o loop percebe pelo teclado
                    self.filter.feed(&buf[..n], &mut |part| match part {
                        Part::Screen(bytes) => emulator.process(bytes),
                        Part::Terminal(bytes) => drop(sys::write_out(bytes)),
                        Part::Setting(bytes) => {
                            if typing {
                                drop(sys::write_out(bytes));
                            }
                        }
                        Part::Question(bytes) => {
                            heard.asked = true;
                            drop(sys::write_out(bytes));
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
    pub fn draw(&self, buf: &mut Buffer, t: &Theme, area: Rect) {
        copy_screen(self.screen(), buf, area);
        let Some((start, end)) = self.selection.as_ref().and_then(Selection::range) else { return };
        let area = area.intersection(buf.area);
        let up = self.screen().scrollback() as i32;
        for y in 0..area.height {
            for (x, cell) in (0..).zip(row_mut(buf, area.x, area.y + y, area.width)) {
                if (start..=end).contains(&(y as i32 - up, x)) {
                    t.mark(cell);
                }
            }
        }
    }
}

/// Devolve ao histórico as linhas que o emulador puxou para a tela que cresceu: o ConPTY vai desenhar
/// por cima delas.
fn push_back(screen: &mut vt100::Screen, rows: u16) {
    // num emulador limpo: o do programa pode estar no meio de uma letra
    let mut clean = vt100::Parser::default();
    std::mem::swap(screen, clean.screen_mut());
    clean.process(format!("\x1b[{rows}S\x1b[{rows}A").as_bytes());
    std::mem::swap(screen, clean.screen_mut());
}

/// A mesma tela, com o histórico, em outra largura. O emulador sozinho corta o fim das linhas e
/// esquece quais continuavam na de baixo. A linha em que uma letra larga não coube continua quebrada:
/// nela o emulador não marca que o texto segue embaixo.
///
/// `keep_top`: a tela começa na mesma linha de antes, e nada do histórico volta para ela.
fn rewrap(screen: &mut vt100::Screen, rows: NonZeroU16, cols: NonZeroU16, keep_top: bool) -> vt100::Parser {
    let mut new = vt100::Parser::new(rows, cols, HISTORY);
    let width = cols.get();
    let (old_rows, old_cols) = (screen.size().0.get() as usize, screen.size().1.get());
    let (past, cursor) = (screen.scrollback_len(), screen.cursor_position());
    let cursor = (past + cursor.0 as usize, cursor.1);

    let blank = |c: &vt100::Cell| !c.has_contents() && !c.is_wide_continuation() && c.bgcolor() == vt100::Color::Default && !c.inverse();
    let style = |c: &vt100::Cell| (c.fgcolor(), c.bgcolor(), [c.bold(), c.dim(), c.italic(), c.underline(), c.inverse()]);
    let plain: Style = (vt100::Color::Default, vt100::Color::Default, [false; 5]);

    // com espaço sobrando embaixo houve um `clear`: a tela é outra, e não a continuação do que subiu
    let foot = old_rows as u16 - 1;
    let cleared = cursor.0 < past + foot as usize && (0..old_cols).all(|x| screen.cell(foot, x).is_none_or(blank));

    let mut out = String::new();
    // onde a escrita está na tela nova, contando do começo do histórico
    let (mut row, mut col, mut now) = (0, 0, plain);
    let (mut top, mut spot, mut end) = (0, (0, 0), 0);
    let mut breaks = 0; // só saem quando vem mais texto: as linhas em branco do fim ficam de fora
    for i in 0..past + old_rows {
        // o emulador só lê o que está à vista
        screen.set_scrollback(past.saturating_sub(i));
        let y = i.saturating_sub(past) as u16;
        let cell = |x| screen.cell(y, x);
        let used = (0..old_cols).rev().find(|x| cell(*x).is_some_and(|c| !blank(c))).map_or(0, |x| x + 1);
        if i == past {
            top = row;
        }
        if used > 0 || i == cursor.0 {
            out.push_str(&"\r\n".repeat(std::mem::take(&mut breaks)));
        }
        for x in 0..used {
            let Some(cell) = cell(x).filter(|c| !c.is_wide_continuation()) else { continue };
            let wide = 1 + cell.is_wide() as u16;
            if col + wide > width {
                (row, col) = (row + 1, 0);
            }
            if (i, x) == cursor {
                spot = (row, col);
            }
            if style(cell) != now {
                now = style(cell);
                out.push_str(&sgr(now));
            }
            out.push_str(if cell.has_contents() { cell.contents() } else { " " });
            col += wide;
        }
        if i == cursor.0 && cursor.1 >= used {
            spot = (row, col + cursor.1 - used);
        }
        if used > 0 || i == cursor.0 {
            end = row;
        }
        if !screen.row_wrapped(y) || cleared && i + 1 == past {
            if now != plain {
                now = plain;
                out.push_str("\x1b[m"); // senão a linha nova nasceria com a cor de fundo
            }
            (row, col, breaks) = (row + 1, 0, breaks + 1);
        }
        new.process(out.as_bytes());
        out.clear();
    }
    screen.set_scrollback(0);

    // depois de um `clear` o topo fica onde estava: senão o que já tinha subido voltaria para a tela
    let rows = rows.get() as usize;
    let bottom = if cleared || keep_top { end.max(top + rows - 1) } else { end };
    new.process("\r\n".repeat(bottom - end).as_bytes());
    let y = (spot.0 + rows).saturating_sub(bottom.max(rows - 1) + 1);
    let hide = if screen.hide_cursor() { "\x1b[?25l" } else { "" };
    let mut place = format!("\x1b[{};{}H{hide}", y + 1, spot.1.min(width - 1) + 1);
    // encostado na borda direita: só escrever a última letra de novo deixa o cursor depois dela
    if let Some(cell) = new.screen().cell(y as u16, width - 1).filter(|c| spot.1 == width && c.has_contents()) {
        place += &(sgr(style(cell)) + cell.contents());
    }
    new.process((place + &screen.input_mode_formatted() + &screen.attributes_formatted()).as_bytes());
    new
}

type Style = (vt100::Color, vt100::Color, [bool; 5]);

/// O estilo como o programa escreveria.
fn sgr((fg, bg, flags): Style) -> String {
    let mut out = "\x1b[0".to_string();
    for (on, code) in flags.into_iter().zip([1, 2, 3, 4, 7]) {
        if on {
            out += &format!(";{code}");
        }
    }
    for (color, base) in [(fg, 38), (bg, 48)] {
        match color {
            vt100::Color::Default => {}
            vt100::Color::Idx(i) => out += &format!(";{base};5;{i}"),
            vt100::Color::Rgb(r, g, b) => out += &format!(";{base};2;{r};{g};{b}"),
        }
    }
    out + "m"
}

/// Esta letra faz parte de uma palavra, nos dois cliques?
pub fn in_word(c: char) -> bool {
    c.is_alphanumeric() || WORD.contains(c)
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

    #[test]
    fn mudar_a_largura_quebra_as_linhas_de_novo() {
        let sizes = |rows, cols| (at_least_one(rows), at_least_one(cols));
        let make = |rows, cols, text: &str| {
            let (rows, cols) = sizes(rows, cols);
            let mut e = vt100::Parser::new(rows, cols, HISTORY);
            e.process(text.as_bytes());
            e
        };
        let to = |e: &mut vt100::Parser, rows, cols| {
            let (rows, cols) = sizes(rows, cols);
            rewrap(e.screen_mut(), rows, cols, false)
        };
        // ir e voltar em qualquer largura é o mesmo que ter nascido nela: texto, cor e cursor
        let long = "\x1b[31mdocker run --rm -it\x1b[0m -v /var/www:/app até o fim\r\n日本\r\n\r\nsai\x1b[44mda\x1b[0m\r\n$ ls -la";
        for (rows, cols) in (3..12).flat_map(|r| (4..70).map(move |c| (r, c))) {
            let mut there = to(&mut make(8, 30, long), rows, cols);
            let born = make(rows, cols, long);
            if rows >= 8 {
                assert_eq!(there.screen().contents(), born.screen().contents(), "{rows}x{cols}");
            }
            let back = to(&mut there, 8, 30);
            let first = make(8, 30, long);
            assert_eq!(back.screen().contents_formatted(), first.screen().contents_formatted(), "{rows}x{cols}");
            assert_eq!(back.screen().cursor_position(), first.screen().cursor_position(), "{rows}x{cols}");
        }
        // com o histórico, a linha comprida continua uma só
        let many: String = (0..300).map(|i| format!("{i:03} {}\r\n", "x".repeat(40))).collect();
        let mut there = to(&mut make(5, 50, &many), 5, 20);
        assert!(there.screen().scrollback_len() > 800);
        assert_eq!(to(&mut there, 5, 50).screen().scrollback_len(), 296);
        // depois de um `clear`, o que subiu não volta
        let mut clean = make(5, 20, &format!("{many}\x1b[H\x1b[2J$ \x1b[?2004h\x1b[?25l"));
        let clean = to(&mut clean, 6, 30);
        assert_eq!((clean.screen().contents().trim(), clean.screen().cursor_position()), ("$", (0, 2)));
        assert!(clean.screen().bracketed_paste() && clean.screen().hide_cursor());
    }

    /// No ConPTY, que redesenha a tela por cima: o topo não muda quando ela cresce, e nada se perde.
    #[test]
    fn crescer_sem_puxar_o_historico() {
        /// Tudo, do começo do histórico ao fim da tela, sem as linhas em branco do fim.
        fn whole(screen: &mut vt100::Screen) -> String {
            let (past, cols) = (screen.scrollback_len(), screen.size().1.get());
            let mut out = String::new();
            for i in (1..=past).rev() {
                screen.set_scrollback(i);
                out += &(screen.rows(0, cols).next().unwrap() + "\n");
            }
            screen.set_scrollback(0);
            screen.rows(0, cols).for_each(|row| out += &(row + "\n"));
            out.trim_end().to_string()
        }
        let make = |rows: u16, cols: u16| {
            let mut e = vt100::Parser::new(at_least_one(rows), at_least_one(cols), HISTORY);
            (0..40).for_each(|i| e.process(format!("{i:02} {} fim{i:02}\r\n", "ab".repeat(12)).as_bytes()));
            e.process(b"$ ls");
            e
        };
        // só mais alto: a mesma tela, com espaço embaixo
        let mut e = make(6, 40);
        let (before, all) = (e.screen().contents(), whole(e.screen_mut()));
        let row = e.screen().cursor_position().0;
        e.set_size(at_least_one(15), at_least_one(40));
        let pulled = e.screen().cursor_position().0 - row;
        assert_eq!(pulled, 9);
        push_back(e.screen_mut(), pulled);
        assert_eq!((e.screen().contents(), e.screen().cursor_position()), (before, (5, 4)));
        assert_eq!(whole(e.screen_mut()), all);
        // qualquer tamanho
        for (rows, cols) in (3..20).flat_map(|r| (6..70).map(move |c| (r, c))) {
            let mut there = rewrap(make(6, 20).screen_mut(), at_least_one(rows), at_least_one(cols), true);
            assert_eq!(whole(there.screen_mut()), whole(make(rows, cols).screen_mut()), "{rows}x{cols}");
        }
    }

    #[test]
    #[ignore = "medida: cargo test --release requebra_rapido -- --ignored --nocapture"]
    fn requebra_rapido() {
        let (rows, cols) = (at_least_one(50), at_least_one(100));
        let mut e = vt100::Parser::new(rows, cols, HISTORY);
        (0..2100).for_each(|i| e.process(format!("\x1b[3{}m{i} {}\r\n", i % 8, "abc ".repeat(23)).as_bytes()));
        let start = Instant::now();
        (0..20).for_each(|i| drop(rewrap(e.screen_mut(), rows, at_least_one(60 + i), false)));
        eprintln!("histórico cheio: {:?} por mudança", start.elapsed() / 20);
    }

    /// Um terminal de 10 colunas por 4 linhas que já escreveu `text`.
    fn wrote(text: &str) -> Term {
        Term {
            program: sys::Program::none(),
            filter: Filter::new(),
            emulator: {
                let mut e = vt100::Parser::new(at_least_one(4), at_least_one(10), HISTORY);
                e.process(text.as_bytes());
                e
            },
            typed: Vec::new(),
            resized: Instant::now(),
            selection: None,
            closed: false,
        }
    }

    #[test]
    fn seleciona_e_copia() {
        let area = Rect::new(5, 2, 10, 4); // a célula (0, 0) dele é a (5, 2) da janela
        let pick = |t: &mut Term, from: (u16, u16), to: (u16, u16), clicks| {
            t.select(area, from.0, from.1, clicks);
            t.extend(area, to.0, to.1);
            t.release()
        };
        // a segunda linha tem 14 letras: quebra só pela largura
        let mut t = wrote("olá mundo\r\nabcdefghijklmn\r\n日本 x");
        assert_eq!(pick(&mut t, (5, 2), (7, 2), 1).as_deref(), Some("olá"));
        assert_eq!(pick(&mut t, (7, 2), (5, 2), 1).as_deref(), Some("olá")); // para trás
        assert_eq!(pick(&mut t, (9, 2), (8, 4), 1).as_deref(), Some("mundo\nabcdefghijklmn"));
        assert_eq!(pick(&mut t, (5, 5), (8, 5), 1).as_deref(), Some("日本"));
        assert_eq!(pick(&mut t, (5, 2), (5, 2), 1), None); // só um clique
        assert!(!t.has_selection());
        assert_eq!(pick(&mut t, (10, 2), (10, 2), 2).as_deref(), Some("mundo"));
        assert_eq!(pick(&mut t, (6, 4), (6, 4), 2).as_deref(), Some("abcdefghijklmn"));
        assert_eq!(pick(&mut t, (6, 4), (6, 4), 3).as_deref(), Some("abcdefghijklmn"));
        assert_eq!(pick(&mut t, (12, 5), (12, 5), 2), None); // no vazio

        // o destaque aparece só no que foi selecionado
        pick(&mut t, (5, 2), (7, 2), 1);
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 8));
        let theme = crate::theme::for_config(&crate::config::Config::default()).0;
        t.draw(&mut buf, &theme, area);
        let lit = buf.area.positions().filter(|p| buf[*p].bg == theme.marked).count();
        assert_eq!(lit, 3);
        assert!(t.deselect() && !t.deselect());
    }

    #[test]
    fn selecao_maior_que_a_tela() {
        let area = Rect::new(0, 1, 10, 4);
        let text: Vec<String> = (0..20).map(|i| format!("linha {i}")).collect();
        let mut t = wrote(&text.join("\r\n"));
        t.select(area, 9, 4, 1);
        for _ in 0..12 {
            t.extend(area, 0, 0); // em cima da área: sobe o histórico
        }
        assert_eq!(t.screen().scrollback(), 12);
        assert_eq!(t.release().unwrap(), text[4..].join("\n"));
        assert_eq!(t.screen().scrollback(), 12); // ler não tira você do lugar
        t.look_back(0);
        assert_eq!(t.selected().unwrap(), text[4..].join("\n"));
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
