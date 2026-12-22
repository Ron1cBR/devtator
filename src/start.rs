//! Primeira vez: uma frase com dois espaços para preencher.
//! Também aparece quando a pasta base não existe mais.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::Line;

use crate::Action;
use crate::config::{self, Config, HARNESSES};
use crate::input::{self, TextInput};
use crate::letters::{self, put};
use crate::search::harness_name;
use crate::theme::{Theme, truncate};

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Path,
    Harness,
    Start,
}

pub struct Start {
    cfg: Config,
    path: TextInput,
    field: Field,
    /// Erro ao salvar.
    error: Option<String>,
}

impl Start {
    /// `first`: primeiro uso, então escolhe o primeiro harness que estiver instalado.
    pub fn new(cfg: &Config, first: bool) -> Self {
        let mut cfg = cfg.clone();
        if first {
            if let Some((_, cmd, _)) = HARNESSES.iter().find(|(_, cmd, _)| config::is_installed(cmd)) {
                cfg.harness = cmd.to_string();
            }
        }
        Self { path: TextInput::new(cfg.base_dir.clone()), cfg, field: Field::Path, error: None }
    }

    pub fn fail(&mut self, msg: String) {
        self.error = Some(msg);
    }

    fn change_harness(&mut self, delta: i64) {
        self.cfg.harness = config::next_harness(&self.cfg.harness, delta);
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.error = None;
        match (key.code, self.field) {
            (KeyCode::Esc | KeyCode::F(2), _) => return Action::Menu,
            (KeyCode::Enter, Field::Start) => match config::resolve_dir(&self.path.text) {
                Some(dir) => {
                    self.cfg.base_dir = dir.to_string_lossy().into_owned();
                    return Action::Saved(self.cfg.clone());
                }
                None => self.field = Field::Path,
            },
            (KeyCode::Down | KeyCode::Enter, Field::Path) => self.field = Field::Harness,
            (KeyCode::Down | KeyCode::Enter, _) => self.field = Field::Start,
            (KeyCode::Up, Field::Start) => self.field = Field::Harness,
            (KeyCode::Up, _) => self.field = Field::Path,
            (KeyCode::Left, Field::Harness) => self.change_harness(-1),
            (KeyCode::Right, Field::Harness) => self.change_harness(1),
            (KeyCode::Tab, Field::Path) => {
                if let Some((name, _)) = input::completion(&self.path) {
                    input::accept(&mut self.path, &name);
                }
            }
            (_, Field::Path) => {
                self.path.key(key);
            }
            _ => {}
        }
        Action::None
    }

    pub fn draw(&self, buf: &mut Buffer, t: &Theme, eye: bool, behind: bool) {
        let area = buf.area;
        let (w, h) = letters::logo_size(area.width);
        let x = letters::center(area, w);
        let room = area.right().saturating_sub(x + 1) as usize;
        // (linha do logo, espaço depois dele, altura de cada pergunta), conforme a altura do terminal
        let (top, gap, step) = match area.height {
            29.. => (3, 4, 5),
            22..29 => (1, 2, 4),
            _ => (0, 0, 4),
        };
        let mut y = if area.height < 22 {
            put(buf, x, 0, t.strong(t.accent, letters::NAME));
            2
        } else {
            if !behind {
                letters::logo(buf, t, x, top, eye);
            }
            top + h + gap
        };

        let ask = |buf: &mut Buffer, y: u16, on: bool, question: &str, answer: Line<'static>, note: String| {
            put(buf, x, y, t.span(t.muted, question.to_string()));
            if on {
                put(buf, x.saturating_sub(2), y + 1, t.strong(t.accent, "›"));
            }
            put(buf, x, y + 1, answer);
            put(buf, x, y + 2, t.span(t.muted, truncate(&note, room)));
        };

        let on = self.field == Field::Path;
        let note = match config::resolve_dir(&self.path.text).map(|d| config::list_subdirs(&d).len()) {
            None => "essa pasta não existe".to_string(),
            Some(1) => "1 pasta aqui".to_string(),
            Some(n) => format!("{n} pastas aqui"),
        };
        // caminho comprido: mostra o pedaço em volta do cursor
        let skip = (self.path.cursor + 2).saturating_sub(room);
        let shown: String = self.path.text.chars().skip(skip).collect();
        let mut answer = Line::from(t.strong(if on { t.accent } else { t.fg }, truncate(&shown, room)));
        if let Some((_, rest)) = input::completion(&self.path).filter(|_| on) {
            answer.push_span(t.span(t.line, rest));
        }
        ask(buf, y, on, "meus projetos ficam em", answer, note);
        if on && eye {
            // o cursor em bloco, por cima da letra onde ele está
            if let Some(cell) = buf.cell_mut((x + (self.path.cursor - skip) as u16, y + 1)) {
                cell.set_fg(t.paper).set_bg(t.accent);
            }
        }
        y += step;

        let on = self.field == Field::Harness;
        let prog = harness_name(&self.cfg.harness);
        let preset = config::preset(&self.cfg.harness);
        let name = preset.map_or(prog.clone(), |(i, _)| HARNESSES[i].0.to_string());
        let answer = match on {
            true => Line::from(vec![t.span(t.muted, "‹ "), t.strong(t.accent, name), t.span(t.muted, " ›")]),
            false => Line::from(t.strong(t.fg, name)),
        };
        let note = match (config::is_installed(&self.cfg.harness), preset) {
            (false, _) => format!("{prog} não encontrado no PATH"),
            (true, Some((_, false))) => "instalado, pede permissão antes de agir".to_string(),
            (true, Some((_, true))) => "instalado, abre sem pedir permissão".to_string(),
            (true, None) => format!("instalado: {}", self.cfg.harness),
        };
        ask(buf, y, on, "e eu abro com", answer, note);
        y += step;

        let on = self.field == Field::Start;
        letters::word(buf, t, x, y, "start", on);
        if on {
            put(buf, x.saturating_sub(2), y + 1, t.strong(t.accent, "›"));
        }

        let hint = area.height.saturating_sub(if area.height >= 22 { 2 } else { 1 });
        let keys: &[(&str, &str)] = match self.field {
            Field::Path => &[("digite", "o caminho"), ("tab", "completa"), ("enter", "continua")],
            Field::Harness => &[("← →", "troca"), ("↑", "volta"), ("enter", "continua")],
            Field::Start => &[("enter", "começa"), ("↑", "volta")],
        };
        match &self.error {
            Some(e) => put(buf, x, hint, t.span(t.error, e.clone())),
            None => put(buf, x, hint, t.keys(keys)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preenche_a_frase_e_comeca() {
        let press = |s: &mut Start, code| s.key(KeyEvent::from(code));
        let cfg = Config { base_dir: "/nao/existe/devtator".into(), ..Config::default() };
        let mut s = Start::new(&cfg, false);
        press(&mut s, KeyCode::Enter);
        press(&mut s, KeyCode::Right);
        assert_eq!(s.cfg.harness, HARNESSES[1].1);
        press(&mut s, KeyCode::Enter);
        assert!(matches!(press(&mut s, KeyCode::Enter), Action::None)); // pasta inválida: volta para ela
        assert!(s.field == Field::Path);

        let tmp = std::env::temp_dir();
        s.path = TextInput::new(tmp.display().to_string());
        press(&mut s, KeyCode::Enter);
        press(&mut s, KeyCode::Enter);
        let Action::Saved(saved) = press(&mut s, KeyCode::Enter) else { panic!("não começou") };
        assert_eq!(std::path::PathBuf::from(saved.base_dir), std::fs::canonicalize(&tmp).unwrap());

        s.cfg.harness = "meu-harness".into(); // comando próprio: → vai para o primeiro, ← para o último
        s.change_harness(1);
        assert_eq!(s.cfg.harness, HARNESSES[0].1);
        s.change_harness(-1);
        assert_eq!(s.cfg.harness, HARNESSES[2].1);
        for (w, h) in [(1, 1), (30, 8), (60, 20), (80, 24), (120, 40)] {
            let t = crate::theme::for_config(&cfg).0;
            s.draw(&mut Buffer::empty(ratatui::layout::Rect::new(0, 0, w, h)), &t, true, false);
        }
    }
}
