//! Menu de opções (F2), no formato do menu de opções do btop:
//! abas, lista de opções, descrição ao lado e `◂ valor ▸`. Tudo é aplicado na hora.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use crate::Action;
use crate::config::{self, Config, HARNESSES, MAX_RECENTS, OPTIONS, OptionInfo, TABS};
use crate::input::{self, TextInput};
use crate::theme::{self, SUP, Theme, spread};

const WIDTH: u16 = 96;
const DESC_WIDTH: u16 = 36;
const KEY_WIDTH: usize = 20;
const MAX_SUGGESTIONS: usize = 5;

/// Opções editadas num campo de texto em vez de `◂ valor ▸`.
fn is_text(key: &str) -> bool {
    matches!(key, "base_dir" | "harness")
}

pub struct Options {
    /// Config sendo editada. Só vai para o arquivo no salvar.
    pub cfg: Config,
    /// Tema da config sendo editada, para a tela mudar na hora.
    pub theme: Theme,
    /// Mudou algo que a lista de projetos atrás precisa recarregar.
    pub dirty: bool,
    tab: usize,
    row: usize,
    themes: Vec<String>,
    editing: Option<TextInput>,
    pick: usize,
    error: Option<String>,
}

impl Options {
    pub fn new(cfg: &Config) -> Self {
        Self {
            theme: theme::for_config(cfg).0,
            cfg: cfg.clone(),
            dirty: false,
            tab: 0,
            row: 0,
            themes: theme::names(),
            editing: None,
            pick: 0,
            error: None,
        }
    }

    pub fn fail(&mut self, msg: String) {
        self.error = Some(msg);
    }

    fn visible(&self) -> Vec<&'static OptionInfo> {
        OPTIONS.iter().filter(|o| o.tab == self.tab).collect()
    }

    fn current(&self) -> &'static OptionInfo {
        self.visible()[self.row]
    }

    fn value(&self, key: &str) -> String {
        let c = &self.cfg;
        let on = |b: bool| if b { "ligado" } else { "desligado" }.to_string();
        match key {
            "base_dir" => config::display(&config::expand_home(&c.base_dir)),
            "harness" => HARNESSES
                .iter()
                .find(|(_, cmd)| *cmd == c.harness)
                .map_or_else(|| c.harness.clone(), |(name, _)| name.to_string()),
            "max_recents" if c.max_recents == 0 => "desligado".to_string(),
            "max_recents" => c.max_recents.to_string(),
            "show_hidden" => on(c.show_hidden),
            "theme" => c.theme.clone(),
            "theme_background" => on(c.theme_background),
            "rounded_corners" => on(c.rounded_corners),
            "show_preview" => on(c.show_preview),
            "show_git_branch" => on(c.show_git_branch),
            _ => String::new(),
        }
    }

    /// `←` `→` numa opção: troca o valor e aplica na hora.
    fn change(&mut self, key: &str, delta: i64) {
        let c = &mut self.cfg;
        match key {
            "harness" => {
                let n = HARNESSES.len() as i64;
                // comando próprio: → vai para o primeiro da lista, ← para o último
                let i = HARNESSES.iter().position(|(_, cmd)| *cmd == c.harness).map_or(
                    if delta > 0 { -1 } else { 0 },
                    |i| i as i64,
                );
                c.harness = HARNESSES[(i + delta).rem_euclid(n) as usize].1.to_string();
            }
            "max_recents" => {
                c.max_recents = (c.max_recents as i64 + delta).clamp(0, MAX_RECENTS as i64) as u32;
            }
            "theme" => {
                let n = self.themes.len() as i64;
                let i = self.themes.iter().position(|t| *t == c.theme).unwrap_or(0) as i64;
                c.theme = self.themes[(i + delta).rem_euclid(n) as usize].clone();
            }
            "show_hidden" => c.show_hidden = !c.show_hidden,
            "theme_background" => c.theme_background = !c.theme_background,
            "rounded_corners" => c.rounded_corners = !c.rounded_corners,
            "show_preview" => c.show_preview = !c.show_preview,
            "show_git_branch" => c.show_git_branch = !c.show_git_branch,
            _ => return,
        }
        self.theme = theme::for_config(&self.cfg).0;
        self.dirty = true;
    }

    fn start_edit(&mut self, key: &str) {
        let text = match key {
            "base_dir" => self.cfg.base_dir.clone(),
            _ => self.cfg.harness.clone(),
        };
        self.editing = Some(TextInput::new(text));
        self.pick = 0;
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.error = None;
        if self.editing.is_some() {
            self.key_edit(key);
            return Action::None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let n = self.visible().len();
        let opt = self.current();
        match key.code {
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Char('s') if ctrl => return Action::Saved(self.cfg.clone()),
            KeyCode::Enter if is_text(opt.key) => self.start_edit(opt.key),
            KeyCode::Enter => return Action::Saved(self.cfg.clone()),
            KeyCode::Tab => {
                self.tab = (self.tab + 1) % TABS.len();
                self.row = 0;
            }
            KeyCode::BackTab => {
                self.tab = (self.tab + TABS.len() - 1) % TABS.len();
                self.row = 0;
            }
            KeyCode::Char(c @ '1'..='9') => {
                let i = c as usize - '1' as usize;
                if i < TABS.len() {
                    self.tab = i;
                    self.row = 0;
                }
            }
            KeyCode::Up => self.row = (self.row + n - 1) % n,
            KeyCode::Down => self.row = (self.row + 1) % n,
            KeyCode::Left => self.change(opt.key, -1),
            KeyCode::Right => self.change(opt.key, 1),
            _ => {}
        }
        Action::None
    }

    fn key_edit(&mut self, key: KeyEvent) {
        let base = self.current().key == "base_dir";
        let hidden = self.cfg.show_hidden;
        let Some(ed) = self.editing.as_mut() else { return };
        let sugg = if base { input::suggestions(ed, hidden) } else { Vec::new() };
        let shown = sugg.len().min(MAX_SUGGESTIONS);
        match key.code {
            KeyCode::Esc => self.editing = None,
            // pasta inválida: Enter completa com a sugestão, igual ao Tab
            KeyCode::Enter | KeyCode::Tab if base && config::resolve_dir(&ed.text).is_none() => {
                match sugg.get(self.pick) {
                    Some((name, _)) => {
                        input::accept(ed, name);
                        self.pick = 0;
                    }
                    None if key.code == KeyCode::Enter => self.error = Some("✗ pasta não existe".into()),
                    None => {}
                }
            }
            KeyCode::Tab if base => {
                if let Some((name, _)) = sugg.get(self.pick) {
                    input::accept(ed, name);
                    self.pick = 0;
                }
            }
            KeyCode::Up if shown > 0 => self.pick = (self.pick + shown - 1) % shown,
            KeyCode::Down if shown > 0 => self.pick = (self.pick + 1) % shown,
            KeyCode::Enter => {
                let text = ed.text.trim().to_string();
                if base {
                    if let Some(dir) = config::resolve_dir(&text) {
                        self.cfg.base_dir = dir.to_string_lossy().into_owned();
                    }
                } else if text.is_empty() {
                    self.error = Some("✗ o comando não pode ficar vazio".into());
                    return;
                } else {
                    self.cfg.harness = text;
                }
                self.editing = None;
                self.dirty = true;
            }
            _ => {
                if ed.key(key) {
                    self.pick = 0;
                }
            }
        }
    }

    fn buttons(&self) -> &'static [(&'static str, &'static str)] {
        let key = self.current().key;
        match (&self.editing, key) {
            (Some(_), "base_dir") => &[("↵", "confirmar"), ("tab", "completar"), ("↑↓", "sugestão"), ("ctrl+←→", "pular /"), ("esc", "cancelar")],
            (Some(_), _) => &[("↵", "confirmar"), ("ctrl+←→", "pular"), ("esc", "cancelar")],
            (None, "base_dir") => &[("↑↓", "opção"), ("↵", "editar"), ("tab", "aba"), ("ctrl+s", "salvar"), ("esc", "cancelar")],
            (None, "harness") => &[("↑↓", "opção"), ("←→", "trocar"), ("↵", "editar"), ("tab", "aba"), ("ctrl+s", "salvar"), ("esc", "cancelar")],
            (None, _) => &[("↑↓", "opção"), ("←→", "valor"), ("tab", "aba"), ("↵", "salvar"), ("esc", "cancelar")],
        }
    }

    /// Linhas da área de edição, abaixo da lista.
    fn edit_rows(&self, ed: &TextInput, width: usize) -> Vec<Line<'static>> {
        let t = &self.theme;
        if self.current().key != "base_dir" {
            let status = match config::is_installed(&ed.text) {
                true => t.span(t.ok, "✓ instalado"),
                false => t.span(t.error, "✗ não encontrado no PATH"),
            };
            return vec![Line::from(status)];
        }
        let sugg = input::suggestions(ed, self.cfg.show_hidden);
        let mut lines = input::suggestion_lines(t, &sugg, self.pick, MAX_SUGGESTIONS, width);
        lines.push(match config::resolve_dir(&ed.text) {
            Some(d) => {
                let n = config::list_subdirs(&d, self.cfg.show_hidden).len();
                Line::from(t.span(t.ok, format!("✓ pasta encontrada · {n} subpastas")))
            }
            None => Line::from(t.span(t.error, "✗ pasta não existe")),
        });
        lines
    }

    pub fn draw(&self, f: &mut Frame) {
        let t = &self.theme;
        let area = f.area();
        let width = area.width.min(WIDTH);

        // a caixa não muda de altura ao trocar de aba
        let list_h = (0..TABS.len()).map(|i| OPTIONS.iter().filter(|o| o.tab == i).count()).max().unwrap_or(0) as u16;
        let edit_h = match (&self.editing, self.current().key) {
            (Some(_), "base_dir") => 1 + 3 + MAX_SUGGESTIONS as u16 + 2,
            (Some(_), _) => 1 + 3 + 1,
            (None, _) => 0,
        };
        let height = 2 + 1 + list_h + edit_h + 1;
        let [col] = Layout::horizontal([Constraint::Length(width)]).flex(Flex::Center).areas(area);
        let [rect] = Layout::vertical([Constraint::Length(height)]).flex(Flex::Center).areas(col);

        let b = t.box_config;
        let mut tags = vec![vec![Span::styled("devtator", t.strong())]];
        for (i, name) in TABS.iter().enumerate() {
            tags.push(match i == self.tab {
                true => vec![t.span(t.accent, SUP[i]), Span::styled(*name, t.strong())],
                false => vec![t.span(t.muted, format!("{}{name}", SUP[i]))],
            });
        }
        let bottom = match &self.error {
            Some(e) => t.edge(b, vec![vec![t.span(t.error, e.clone())]], false),
            None => t.buttons(b, self.buttons()),
        };
        let block = t
            .panel(b)
            .style(t.base())
            .title_top(t.edge(b, tags, false))
            .title_top(t.edge(b, vec![vec![t.span(t.muted, "opções")]], true))
            .title_bottom(bottom);
        let inner = block.inner(rect);
        f.render_widget(Clear, rect);
        f.render_widget(block, rect);

        let [left, sep, right] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(3), Constraint::Length(DESC_WIDTH)]).areas(inner);
        let lw = left.width as usize;

        // lista de opções
        let selected = self.current().key;
        for (i, opt) in self.visible().iter().enumerate() {
            let sel = opt.key == selected;
            let value = self.value(opt.key);
            let value = match (sel && self.editing.is_none(), is_text(opt.key) && opt.key != "harness") {
                (true, false) => vec![t.span(t.accent, "◂ "), Span::styled(value, t.strong()), t.span(t.accent, " ▸")],
                (true, true) => vec![Span::styled(value, t.strong())],
                (false, _) => vec![Span::raw(value)],
            };
            let mut spans = vec![if sel { t.span(t.accent, "▌") } else { Span::raw(" ") }];
            let key_style = if sel { Style::new().fg(t.selected_fg) } else { Style::new().fg(t.muted) };
            spans.push(Span::styled(format!("{:<KEY_WIDTH$}", opt.key), key_style));
            spans.extend(value);
            let mut line = spread(spans, vec![], lw);
            if sel {
                line = line.style(Style::new().bg(t.selected_bg));
            }
            let r = Rect { x: left.x, y: left.y + 1 + i as u16, width: left.width, height: 1 };
            f.render_widget(Paragraph::new(line), r);
        }

        // área de edição
        if let Some(ed) = &self.editing {
            let mut y = left.y + 1 + list_h + 1;
            let title = Line::from(vec![t.span(t.muted, "editar "), Span::styled(selected, t.strong())]);
            f.render_widget(Paragraph::new(title), Rect { y: y - 1, height: 1, ..left });
            input::draw(f, Rect { y, height: 3, ..left }, ed, t);
            y += 3;
            for line in self.edit_rows(ed, lw) {
                if y >= inner.bottom() {
                    break;
                }
                f.render_widget(Paragraph::new(line), Rect { y, height: 1, ..left });
                y += 1;
            }
        }

        // divisória e descrição
        let bar: Vec<Line> = (0..sep.height).map(|_| Line::from(t.span(t.inactive, " │ "))).collect();
        f.render_widget(Paragraph::new(bar), sep);
        let mut desc: Vec<Line> = vec![Line::default()];
        desc.extend(self.current().desc.lines().map(|l| Line::from(l.to_string())));
        if is_text(selected) && self.editing.is_none() {
            desc.push(Line::default());
            desc.push(Line::from(vec![t.span(t.accent, "↵"), t.span(t.muted, " edita o texto")]));
        }
        f.render_widget(Paragraph::new(desc).wrap(Wrap { trim: false }), right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(o: &mut Options, code: KeyCode) -> Action {
        o.key(KeyEvent::from(code))
    }

    #[test]
    fn muda_valores_e_salva() {
        let cfg = Config::default();
        let mut o = Options::new(&cfg);
        // aba geral: base_dir, harness, max_recents, show_hidden
        press(&mut o, KeyCode::Down); // harness
        press(&mut o, KeyCode::Right);
        assert_eq!(o.cfg.harness, HARNESSES[1].1);
        press(&mut o, KeyCode::Down); // max_recents
        for _ in 0..100 {
            press(&mut o, KeyCode::Right);
        }
        assert_eq!(o.cfg.max_recents, MAX_RECENTS); // não passa do limite

        press(&mut o, KeyCode::Tab); // aba visual: theme, theme_background...
        press(&mut o, KeyCode::Down);
        press(&mut o, KeyCode::Left);
        assert!(!o.cfg.theme_background);
        assert!(o.dirty);

        match press(&mut o, KeyCode::Enter) {
            Action::Saved(saved) => assert_eq!(saved, o.cfg),
            _ => panic!("Enter numa opção de valor salva"),
        }
        assert!(matches!(press(&mut o, KeyCode::Esc), Action::Cancel));
        assert_eq!(cfg, Config::default()); // a config original não muda
    }

    #[test]
    fn edita_comando_do_harness() {
        let mut o = Options::new(&Config::default());
        press(&mut o, KeyCode::Down); // harness
        press(&mut o, KeyCode::Enter); // abre o campo
        assert!(o.editing.is_some());
        press(&mut o, KeyCode::Char('u')); // ainda é texto, não atalho
        let mut ctrl_u = KeyEvent::from(KeyCode::Char('u'));
        ctrl_u.modifiers = KeyModifiers::CONTROL;
        o.key(ctrl_u); // apaga tudo
        press(&mut o, KeyCode::Enter);
        assert!(o.error.is_some()); // vazio não vale
        for c in "meu-harness --x".chars() {
            press(&mut o, KeyCode::Char(c));
        }
        press(&mut o, KeyCode::Enter);
        assert_eq!(o.cfg.harness, "meu-harness --x");
        assert!(o.editing.is_none());
    }
}
