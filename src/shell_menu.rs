//! O menu do botão direito em cima de um terminal da sessão.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::letters::put;
use crate::panes::{Cut, Id};
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Copy,
    Paste,
    Split(Cut),
    Zoom,
    Close,
}

const ITEMS: [Item; 6] =
    [Item::Copy, Item::Paste, Item::Split(Cut::Side), Item::Split(Cut::Below), Item::Zoom, Item::Close];
const WIDTH: u16 = 28;
const HEIGHT: u16 = ITEMS.len() as u16 + 2;

pub enum Answer {
    None,
    Back,
    Pick(Item),
}

pub struct ShellMenu {
    /// O terminal de que ele é.
    pub id: Id,
    at: Position,
    /// O que dá para usar agora, na ordem de `ITEMS`.
    on: [bool; ITEMS.len()],
    row: usize,
    zoomed: bool,
    /// Tem algo rodando: fechar pergunta antes.
    busy: bool,
    asked: bool,
}

impl ShellMenu {
    pub fn new(id: Id, at: Position, on: impl Fn(Item) -> bool, zoomed: bool, busy: bool) -> Self {
        let on = ITEMS.map(on);
        let row = on.iter().position(|on| *on).unwrap_or(0);
        Self { id, at, on, row, zoomed, busy, asked: false }
    }

    /// Junto do ponteiro, sem sair da tela.
    fn rect(&self, area: Rect) -> Rect {
        let (w, h) = (WIDTH.min(area.width), HEIGHT.min(area.height));
        Rect { x: self.at.x.min(area.right() - w), y: self.at.y.min(area.bottom() - h), width: w, height: h }
    }

    fn step(&mut self, by: usize) {
        let next = (1..=ITEMS.len()).map(|n| (self.row + n * by) % ITEMS.len()).find(|row| self.on[*row]);
        self.row = next.unwrap_or(self.row);
    }

    fn pick(&mut self) -> Answer {
        let item = ITEMS[self.row];
        if !self.on[self.row] {
            return Answer::None;
        }
        if item == Item::Close && self.busy && !self.asked {
            self.asked = true;
            return Answer::None;
        }
        Answer::Pick(item)
    }

    pub fn key(&mut self, key: KeyEvent) -> Answer {
        match key.code {
            KeyCode::Up => self.step(ITEMS.len() - 1),
            KeyCode::Down => self.step(1),
            KeyCode::Enter => return self.pick(),
            KeyCode::Esc | KeyCode::F(6) => return Answer::Back,
            _ => {}
        }
        Answer::None
    }

    /// Passar por cima seleciona, clicar escolhe, clicar fora fecha.
    pub fn mouse(&mut self, ev: MouseEvent, area: Rect) -> Answer {
        let (at, rect) = (Position::new(ev.column, ev.row), self.rect(area));
        let press = matches!(ev.kind, MouseEventKind::Down(_));
        if !rect.contains(at) {
            return if press { Answer::Back } else { Answer::None };
        }
        let row = at.y.wrapping_sub(rect.y + 1) as usize;
        if self.on.get(row) == Some(&true) {
            self.row = row;
            if ev.kind == MouseEventKind::Down(MouseButton::Left) {
                return self.pick();
            }
        }
        Answer::None
    }

    pub fn draw(&self, f: &mut Frame, t: &Theme) {
        let rect = self.rect(f.area());
        t.fill(f, rect);
        f.render_widget(t.panel(t.line), rect);
        let buf = f.buffer_mut();
        for (i, y) in (rect.y + 1..rect.bottom().saturating_sub(1)).enumerate() {
            let name = match ITEMS[i] {
                Item::Copy => "❐ copiar",
                Item::Paste => "▤ colar",
                Item::Split(Cut::Side) => "◫ dividir na vertical",
                Item::Split(Cut::Below) => "⊟ dividir na horizontal",
                Item::Zoom if self.zoomed => "↙ voltar ao tamanho",
                Item::Zoom => "↗ ampliar",
                Item::Close if self.asked => "× fechar mesmo assim",
                Item::Close => "× fechar",
            };
            let text = match self.on[i] {
                false => t.span(t.line, name),
                true if ITEMS[i] == Item::Close && self.asked => t.strong(t.error, name),
                true => t.span(t.fg, name),
            };
            let sel = i == self.row && self.on[i];
            put(buf, rect.x + 1, y, t.item(sel, vec![text], vec![], rect.width.saturating_sub(2) as usize));
        }
    }
}
