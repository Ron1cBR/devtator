//! O campo que troca a pasta do diff. O resto do nome da pasta aparece apagado, e Tab completa.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::config;
use crate::input::{self, TextInput};
use crate::letters::put;
use crate::theme::{Theme, truncate};

const MISSING: &str = "essa pasta não existe";

pub enum Answer {
    None,
    Back,
    Open(PathBuf),
}

pub struct DiffPath {
    input: TextInput,
    /// A pasta que completa o que foi digitado, e o que falta dela.
    ghost: Option<(String, String)>,
    missing: bool,
}

impl DiffPath {
    pub fn new(dir: &Path) -> Self {
        let text = format!("{}/", config::display(dir).trim_end_matches('/'));
        Self { input: TextInput::new(text), ghost: None, missing: false }
    }

    fn changed(&mut self) {
        (self.ghost, self.missing) = (input::completion(&self.input), false);
    }

    fn complete(&mut self) {
        if let Some((name, _)) = self.ghost.take() {
            input::accept(&mut self.input, &name);
            self.changed();
        }
    }

    fn open(&mut self) -> Answer {
        // `mot` + Enter vale como Tab + Enter
        if config::resolve_dir(&self.input.text).is_none() {
            self.complete();
        }
        match config::resolve_dir(&self.input.text) {
            Some(dir) => Answer::Open(dir),
            None => {
                self.missing = true;
                Answer::None
            }
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Answer {
        match key.code {
            KeyCode::Esc => return Answer::Back,
            KeyCode::Enter => return self.open(),
            KeyCode::Tab => self.complete(),
            _ => {
                if self.input.key(key) {
                    self.changed();
                }
            }
        }
        Answer::None
    }

    pub fn paste(&mut self, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            self.input.key(KeyCode::Char(c).into());
        }
        self.changed();
    }

    /// Clicar fora do campo cancela.
    pub fn mouse(&mut self, ev: MouseEvent, area: Rect) -> Answer {
        let field = Rect { height: 1, ..area };
        let out = matches!(ev.kind, MouseEventKind::Down(_)) && !field.contains((ev.column, ev.row).into());
        if out { Answer::Back } else { Answer::None }
    }

    /// Na primeira linha de `area`, no lugar do caminho.
    pub fn draw(&self, f: &mut Frame, t: &Theme, area: Rect) {
        if area.width < 8 || area.height == 0 {
            return;
        }
        let field = Rect { height: 1, ..area };
        t.fill(f, field);
        let room = field.width as usize - 2;
        // o fim do caminho é o que interessa: o começo sai se não couber
        let skip = (self.input.cursor + 1).saturating_sub(room);
        let shown: String = self.input.text.chars().skip(skip).take(room).collect();
        let left = room - shown.chars().count();
        let (color, after) = match &self.ghost {
            _ if self.missing => (t.error, format!("  {MISSING}")),
            Some((_, rest)) => (t.fg, rest.clone()),
            None => (t.fg, String::new()),
        };
        let after: Span = t.span(t.muted, truncate(&after, left));
        let buf = f.buffer_mut();
        put(buf, field.x + 1, field.y, Line::from(vec![t.strong(color, shown), after]));
        buf.set_style(field, Style::new().bg(t.select));
        // ponytail: conta uma coluna por letra; nome de pasta com letra larga desloca o cursor
        f.set_cursor_position((field.x + 1 + (self.input.cursor - skip) as u16, field.y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton};
    use std::fs;

    #[test]
    fn escolhe_a_pasta() {
        let tmp = std::env::temp_dir().join(format!("devtator-caminho-{}", std::process::id()));
        for dir in ["amostras", "motor-regras/src"] {
            fs::create_dir_all(tmp.join(dir)).unwrap();
        }
        let tmp = crate::sys::resolve(&tmp).unwrap();
        let press = |p: &mut DiffPath, code: KeyCode| match p.key(code.into()) {
            Answer::Open(dir) => Some(dir),
            _ => None,
        };
        let ghost = |p: &DiffPath| p.ghost.as_ref().map(|g| g.1.clone());

        let mut p = DiffPath::new(&tmp);
        assert_eq!(ghost(&p), None); // nada digitado: nada sugerido
        "mot".chars().for_each(|c| drop(press(&mut p, KeyCode::Char(c))));
        assert_eq!(ghost(&p).as_deref(), Some("or-regras"));
        press(&mut p, KeyCode::Tab);
        assert!(p.input.text.ends_with("/motor-regras/"));
        press(&mut p, KeyCode::Char('s'));
        press(&mut p, KeyCode::Tab); // e segue para a de dentro
        assert_eq!(press(&mut p, KeyCode::Enter), Some(tmp.join("motor-regras/src")));

        // sem o Tab também, e a barra digitada de novo não atrapalha
        let mut p = DiffPath::new(&tmp);
        p.paste("/mot\n");
        assert_eq!(press(&mut p, KeyCode::Enter), Some(tmp.join("motor-regras")));
        assert_eq!(press(&mut DiffPath::new(&tmp), KeyCode::Enter), Some(tmp.clone()));

        let mut p = DiffPath::new(&tmp);
        p.paste("zzz");
        assert!(press(&mut p, KeyCode::Enter).is_none() && p.missing);

        let area = Rect::new(50, 1, 40, 20);
        let mut click = |x, y| {
            let kind = MouseEventKind::Down(MouseButton::Left);
            p.mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }, area)
        };
        assert!(matches!(click(55, 1), Answer::None) && matches!(click(55, 2), Answer::Back));

        // nenhum tamanho quebra
        let t = crate::theme::for_config(&config::Config::default()).0;
        for (w, h) in (0..40).flat_map(|w| (0..4).map(move |h| (w, h))) {
            let mut out = ratatui::Terminal::new(ratatui::backend::TestBackend::new(40, 12)).unwrap();
            out.draw(|f| p.draw(f, &t, Rect::new(0, 0, w, h))).unwrap();
        }
        fs::remove_dir_all(&tmp).unwrap();
    }
}
