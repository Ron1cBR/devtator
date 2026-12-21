//! Assistente do primeiro uso: pasta base, harness, tema e revisar.
//! Depois do primeiro uso, quem configura é o menu de opções (F2).

use std::cmp::Ordering;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::Action;
use crate::config::{self, Config, HARNESSES};
use crate::input::{self, TextInput};
use crate::theme::{self, Theme, spread};

const OTHER: usize = HARNESSES.len(); // "Outro comando…"
const STEPS: [&str; 4] = ["pasta", "harness", "tema", "revisar"];
const MAX_WIDTH: u16 = 78;
/// Sugestões visíveis abaixo do campo. O espaço fica reservado para a caixa não pular.
const MAX_SUGGESTIONS: usize = 6;

pub struct Setup {
    step: usize,
    /// Opções que não têm passo próprio (show_hidden, rounded_corners...) vêm daqui.
    cfg: Config,
    base: TextInput,
    /// Sugestão selecionada abaixo do campo da pasta.
    pick: usize,
    choice: usize,
    custom: TextInput,
    themes: Vec<String>,
    theme_idx: usize,
    /// Tema em uso na tela. Muda na hora no passo Tema.
    theme: Theme,
    /// Aviso de por que a configuração abriu (ex.: pasta base apagada).
    note: Option<String>,
    error: Option<String>,
}

enum Row<'a> {
    Text(Line<'a>),
    Input(&'a TextInput),
    /// Amostra de uma caixa no tema escolhido.
    Sample,
}

impl Row<'_> {
    fn height(&self) -> u16 {
        match self {
            Row::Text(_) => 1,
            Row::Input(_) => 3,
            Row::Sample => 4,
        }
    }
}

impl Setup {
    pub fn new(prev: Option<&Config>, note: Option<String>) -> Self {
        let cfg = prev.cloned().unwrap_or_default();
        let (choice, custom) = match HARNESSES.iter().position(|(_, cmd)| *cmd == cfg.harness) {
            Some(i) => (i, TextInput::default()),
            None => (OTHER, TextInput::new(cfg.harness.clone())),
        };
        let themes = theme::names();
        let theme_idx = themes.iter().position(|n| *n == cfg.theme).unwrap_or(0);
        let (theme, _) = theme::for_config(&cfg);
        Self {
            step: 0,
            base: TextInput::new(cfg.base_dir.clone()),
            pick: 0,
            choice,
            custom,
            themes,
            theme_idx,
            theme,
            cfg,
            note,
            error: None,
        }
    }

    pub fn fail(&mut self, msg: String) {
        self.error = Some(msg);
    }

    fn harness(&self) -> String {
        match HARNESSES.get(self.choice) {
            Some((_, cmd)) => cmd.to_string(),
            None => self.custom.text.trim().to_string(),
        }
    }

    fn set_theme(&mut self, delta: isize) {
        let n = self.themes.len() as isize;
        self.theme_idx = (self.theme_idx as isize + delta).rem_euclid(n) as usize;
        self.cfg.theme = self.themes[self.theme_idx].clone();
        self.theme = theme::for_config(&self.cfg).0;
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.error = None;
        match self.step {
            0 => return self.key_base(key),
            1 => self.key_harness(key),
            2 => match key.code {
                KeyCode::Esc => self.step = 1,
                KeyCode::Left => self.set_theme(-1),
                KeyCode::Right => self.set_theme(1),
                KeyCode::Enter => self.step = 3,
                _ => {}
            },
            _ => match key.code {
                KeyCode::Esc => self.step = 2,
                KeyCode::Enter => match config::resolve_dir(&self.base.text) {
                    Some(dir) => {
                        let mut cfg = self.cfg.clone();
                        cfg.base_dir = dir.to_string_lossy().into_owned();
                        cfg.harness = self.harness();
                        return Action::Saved(cfg);
                    }
                    None => self.step = 0, // pasta sumiu entre o passo 1 e o 4
                },
                _ => {}
            },
        }
        Action::None
    }

    fn key_base(&mut self, key: KeyEvent) -> Action {
        let sugg = input::suggestions(&self.base, self.cfg.show_hidden);
        let shown = sugg.len().min(MAX_SUGGESTIONS);
        match key.code {
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Enter if config::resolve_dir(&self.base.text).is_some() => self.step = 1,
            // Enter com a pasta inválida completa com a sugestão, igual ao Tab
            KeyCode::Enter | KeyCode::Tab => {
                if let Some((name, _)) = sugg.get(self.pick) {
                    input::accept(&mut self.base, name);
                    self.pick = 0;
                }
            }
            KeyCode::Up if shown > 0 => self.pick = (self.pick + shown - 1) % shown,
            KeyCode::Down if shown > 0 => self.pick = (self.pick + 1) % shown,
            _ => {
                if self.base.key(key) {
                    self.pick = 0;
                }
            }
        }
        Action::None
    }

    fn key_harness(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.step = 0,
            KeyCode::Up => self.choice = (self.choice + OTHER) % (OTHER + 1),
            KeyCode::Down => self.choice = (self.choice + 1) % (OTHER + 1),
            KeyCode::Enter if !self.harness().is_empty() => self.step = 2,
            _ if self.choice == OTHER => {
                self.custom.key(key);
            }
            _ => {}
        }
    }

    fn installed(&self, cmd: &str) -> Span<'static> {
        let t = &self.theme;
        match config::is_installed(cmd) {
            true => t.span(t.ok, "✓ instalado"),
            false => t.span(t.error, "✗ não encontrado"),
        }
    }

    fn rows(&self, width: usize) -> Vec<Row<'_>> {
        let t = &self.theme;
        let blank = || Row::Text(Line::default());
        let question = |q: &'static str| Row::Text(Line::from(Span::styled(q, t.strong())));
        let mut rows = vec![blank()];
        match self.step {
            0 => {
                rows.push(question("Onde ficam os seus projetos?"));
                rows.push(Row::Input(&self.base));
                let sugg = input::suggestions(&self.base, self.cfg.show_hidden);
                for line in input::suggestion_lines(t, &sugg, self.pick, MAX_SUGGESTIONS, width) {
                    rows.push(Row::Text(line));
                }
                rows.push(Row::Text(match (config::resolve_dir(&self.base.text), sugg.get(self.pick)) {
                    (Some(d), _) => {
                        let n = config::list_subdirs(&d, self.cfg.show_hidden).len();
                        let s = if n == 1 { "subpasta" } else { "subpastas" };
                        Line::from(t.span(t.ok, format!("✓ pasta encontrada · {n} {s}")))
                    }
                    (None, Some((name, _))) => Line::from(vec![
                        t.span(t.error, "✗ pasta não existe · "),
                        t.span(t.accent, "↵"),
                        t.span(t.muted, format!(" completa com {name}/")),
                    ]),
                    (None, None) => Line::from(t.span(t.error, "✗ pasta não existe")),
                }));
                if let Some(note) = &self.note {
                    rows.push(Row::Text(Line::from(t.span(t.warn, note.clone()))));
                }
            }
            1 => {
                rows.push(question("Qual harness abrir nos projetos?"));
                rows.push(blank());
                let names = HARNESSES.iter().map(|(name, _)| *name).chain(["Outro comando…"]);
                for (i, name) in names.enumerate() {
                    let sel = i == self.choice;
                    let marker = if sel { t.span(t.accent, "▌") } else { Span::raw(" ") };
                    let label = match sel {
                        true => Span::styled(name, Style::new().fg(t.selected_fg)),
                        false => Span::raw(name),
                    };
                    let status = match HARNESSES.get(i) {
                        Some((_, cmd)) => vec![self.installed(cmd)],
                        None if !self.custom.text.trim().is_empty() => vec![self.installed(&self.custom.text)],
                        None => vec![],
                    };
                    let mut line = spread(vec![marker, label], status, width);
                    if sel {
                        line = line.style(Style::new().bg(t.selected_bg));
                    }
                    rows.push(Row::Text(line));
                }
                if self.choice == OTHER {
                    rows.push(Row::Input(&self.custom));
                }
                rows.push(blank());
                let cmd = self.harness();
                rows.push(Row::Text(match cmd.is_empty() {
                    true => Line::from(t.span(t.muted, "digite o comando que abre o harness")),
                    false => Line::from(vec![t.span(t.muted, "comando: "), Span::raw(cmd)]),
                }));
            }
            2 => {
                rows.push(question("Qual tema usar?"));
                rows.push(blank());
                let name = self.themes[self.theme_idx].clone();
                let count = format!("{} de {}", self.theme_idx + 1, self.themes.len());
                rows.push(Row::Text(spread(
                    vec![Span::raw("   "), t.span(t.accent, "◂  "), Span::styled(name, t.strong()), t.span(t.accent, "  ▸")],
                    vec![t.span(t.muted, count)],
                    width,
                )));
                rows.push(blank());
                rows.push(Row::Sample);
                rows.push(Row::Text(Line::from(vec![
                    t.span(t.ok, "✓ ok"),
                    Span::raw("    "),
                    t.span(t.warn, "● aviso"),
                    Span::raw("    "),
                    t.span(t.error, "✗ erro"),
                ])));
                rows.push(blank());
                let dir = config::display(&theme::user_dir());
                rows.push(Row::Text(Line::from(t.span(t.muted, format!("seus temas: {dir}")))));
            }
            _ => {
                let base = config::resolve_dir(&self.base.text);
                let n = base.as_ref().map_or(0, |d| config::list_subdirs(d, self.cfg.show_hidden).len());
                let label = |l: &'static str| t.span(t.muted, format!("{l:<12}"));
                let shown = base.map(|d| d.display().to_string()).unwrap_or_default();
                rows.push(Row::Text(spread(
                    vec![label("Pasta base"), Span::raw(shown)],
                    vec![t.span(t.muted, format!("{n} subpastas"))],
                    width,
                )));
                rows.push(Row::Text(Line::from(vec![label("Harness"), Span::raw(self.harness())])));
                rows.push(Row::Text(Line::from(vec![label("Tema"), Span::raw(self.cfg.theme.clone())])));
                rows.push(Row::Text(spread(
                    vec![label("Arquivo"), Span::raw(config::display(&config::path()))],
                    vec![t.span(t.muted, "F2 muda depois")],
                    width,
                )));
            }
        }
        if let Some(e) = &self.error {
            rows.push(blank());
            rows.push(Row::Text(Line::from(t.span(t.error, e.clone()))));
        }
        rows.push(blank());
        rows
    }

    /// Caixa de exemplo no tema escolhido, para ver o tema antes de escolher.
    fn draw_sample(&self, f: &mut Frame, area: Rect) {
        let t = &self.theme;
        let width = area.width.min(46);
        let area = Rect { width, ..area };
        let block = t.panel(t.box_list).title_top(t.edge(t.box_list, vec![t.heading("²", "projetos")], false));
        let w = block.inner(area).width.saturating_sub(1) as usize;
        let sel = spread(
            vec![t.span(t.accent, "▌"), Span::styled("loja", Style::new().fg(t.selected_fg))],
            vec![t.span(t.accent, "★"), Span::raw("  "), t.span(t.muted, "main")],
            w + 1,
        )
        .style(Style::new().bg(t.selected_bg));
        let other = spread(vec![Span::raw(" notas")], vec![t.span(t.muted, "develop")], w + 1);
        f.render_widget(Paragraph::new(vec![sel, other]).block(block), area);
    }

    pub fn draw(&self, f: &mut Frame) {
        let t = &self.theme;
        let area = f.area();
        t.fill(f, area);
        let width = area.width.min(MAX_WIDTH);
        let rows = self.rows(width.saturating_sub(4) as usize);
        let height = rows.iter().map(Row::height).sum::<u16>() + 2;

        let [col] = Layout::horizontal([Constraint::Length(width)]).flex(Flex::Center).areas(area);
        let [rect] = Layout::vertical([Constraint::Length(height)]).flex(Flex::Center).areas(col);

        let b = t.box_config;
        let mut tags = vec![vec![Span::styled("devtator", t.strong())]];
        for (i, name) in STEPS.iter().enumerate() {
            tags.push(vec![match i.cmp(&self.step) {
                Ordering::Less => t.span(t.ok, format!("✓{name}")),
                Ordering::Equal => t.span(t.accent, format!("●{name}")),
                Ordering::Greater => t.span(t.muted, format!("○{name}")),
            }]);
        }
        let footer: &[(&str, &str)] = match self.step {
            0 => &[("↵", "próximo"), ("tab", "completar"), ("↑↓", "sugestão"), ("ctrl+←→", "pular /"), ("esc", "sair")],
            1 if self.choice == OTHER => &[("↵", "escolher"), ("↑↓", "mover"), ("ctrl+←→", "pular"), ("esc", "voltar")],
            1 => &[("↵", "escolher"), ("↑↓", "mover"), ("esc", "voltar")],
            2 => &[("↵", "escolher"), ("←→", "trocar"), ("esc", "voltar")],
            _ => &[("↵", "salvar e abrir"), ("esc", "voltar")],
        };
        let progress = format!("{}/{}", self.step + 1, STEPS.len());
        let block = t
            .panel(b)
            .title_top(t.edge(b, tags, false))
            .title_top(t.edge(b, vec![vec![t.span(t.muted, progress)]], true))
            .title_bottom(t.buttons(b, footer));
        let inner = block.inner(rect);
        f.render_widget(block, rect);

        let mut y = inner.y;
        for row in rows {
            let h = row.height();
            if y + h > inner.bottom() {
                break;
            }
            let r = Rect { x: inner.x, y, width: inner.width, height: h };
            match row {
                Row::Text(line) => f.render_widget(Paragraph::new(line), r),
                Row::Input(text) => input::draw(f, r, text, t),
                Row::Sample => self.draw_sample(f, r),
            }
            y += h;
        }
    }
}
