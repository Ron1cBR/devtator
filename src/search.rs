//! Tela de busca: lista de pastas com filtro fuzzy e prévia à direita.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

use crate::Action;
use crate::config;
use crate::theme::{self, accent, error, keys, muted, panel, spread};

/// Largura mínima para mostrar a prévia ao lado da lista.
const WIDE: u16 = 80;

struct Entry {
    name: String,
    branch: Option<String>,
    recent: bool,
}

pub struct Search {
    cwd: PathBuf,
    pub recents: Vec<PathBuf>,
    pub harness: String,
    entries: Vec<Entry>,
    query: String,
    /// Índice em `entries` + posições das letras que casaram com a busca.
    filtered: Vec<(usize, Vec<usize>)>,
    state: ListState,
    warning: Option<String>,
}

/// Letras da busca na mesma ordem dentro do nome, sem diferenciar maiúsculas.
/// Devolve (pontuação, posições). Pontuação menor é melhor: soma dos saltos
/// entre as letras + posição da primeira. None = não casa.
pub fn fuzzy(query: &str, name: &str) -> Option<(usize, Vec<usize>)> {
    let chars: Vec<char> = name.chars().collect();
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let (mut start, mut score, mut positions) = (0, 0, Vec::new());
    for q in query.chars() {
        let found = start + chars[start..].iter().position(|&c| same(c, q))?;
        score += match positions.last() {
            Some(&last) => found - last - 1,
            None => found,
        };
        positions.push(found);
        start = found + 1;
    }
    Some((score, positions))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Nome curto do harness para o canto do topo. Ex.: `claude · skip`.
fn harness_label(cmd: &str) -> String {
    let prog = config::program(cmd).unwrap_or("?");
    let name = Path::new(prog).file_name().and_then(|n| n.to_str()).unwrap_or(prog);
    let skip = ["--dangerously-skip-permissions", "--yolo", "--trust-all-tools"];
    match skip.iter().any(|flag| cmd.split_whitespace().any(|t| t == *flag)) {
        true => format!("{name} · skip"),
        false => name.to_string(),
    }
}

impl Search {
    pub fn new(base: PathBuf, harness: String) -> Self {
        let mut search = Self {
            cwd: base,
            recents: config::load_recents(),
            harness,
            entries: Vec::new(),
            query: String::new(),
            filtered: Vec::new(),
            state: ListState::default(),
            warning: None,
        };
        search.load(None);
        search
    }

    /// Lê as subpastas de `cwd` (recentes primeiro) e limpa o filtro.
    fn load(&mut self, select: Option<&str>) {
        let mut entries: Vec<Entry> = config::list_subdirs(&self.cwd)
            .into_iter()
            .map(|name| {
                let path = self.cwd.join(&name);
                Entry {
                    branch: config::git_branch(&path),
                    recent: self.recents.contains(&path),
                    name,
                }
            })
            .collect();
        entries.sort_by_key(|e| {
            let path = self.cwd.join(&e.name);
            self.recents.iter().position(|r| *r == path).unwrap_or(usize::MAX)
        });
        self.entries = entries;
        self.query.clear();
        self.refilter();
        if let Some(name) = select {
            if let Some(row) = self.filtered.iter().position(|(i, _)| self.entries[*i].name == name) {
                self.state.select(Some(row));
            }
        }
    }

    fn refilter(&mut self) {
        let mut hits: Vec<(usize, usize, Vec<usize>)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| fuzzy(&self.query, &e.name).map(|(score, pos)| (score, i, pos)))
            .collect();
        hits.sort_by_key(|h| h.0); // estável: empate mantém recentes no topo
        self.filtered = hits.into_iter().map(|(_, i, pos)| (i, pos)).collect();
        self.state.select(if self.filtered.is_empty() { None } else { Some(0) });
    }

    fn selected(&self) -> Option<PathBuf> {
        let row = self.state.selected()?;
        Some(self.cwd.join(&self.entries[self.filtered[row].0].name))
    }

    fn enter(&mut self) {
        if let Some(path) = self.selected() {
            self.cwd = path;
            self.load(None);
        }
    }

    fn up(&mut self) {
        if self.cwd.parent().is_none() {
            return; // já está na raiz /
        }
        let child = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
        self.cwd.pop();
        self.load(child.as_deref());
    }

    fn step(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let row = self.state.selected().unwrap_or(0) as isize;
        self.state.select(Some((row + delta).rem_euclid(len) as usize));
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.warning = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refilter();
            }
            KeyCode::Esc => return Action::Quit,
            KeyCode::F(2) => return Action::OpenSetup,
            KeyCode::Char('g') if ctrl => return Action::OpenSetup,
            KeyCode::Enter => {
                let dir = self.selected().or_else(|| self.entries.is_empty().then(|| self.cwd.clone()));
                if let Some(dir) = dir {
                    if config::is_installed(&self.harness) {
                        return Action::Open(dir);
                    }
                    let prog = config::program(&self.harness).unwrap_or("harness");
                    self.warning = Some(format!("✗ {prog} não encontrado no PATH · F2 configurar"));
                }
            }
            KeyCode::Right | KeyCode::Char('/') => self.enter(),
            KeyCode::Left => self.up(),
            KeyCode::Backspace if self.query.is_empty() => self.up(),
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
            }
            KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::Char(c) if !ctrl => {
                self.query.push(c);
                self.refilter();
            }
            _ => {}
        }
        Action::None
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let [top, body, foot] =
            Layout::vertical([Constraint::Length(3), Constraint::Min(0), Constraint::Length(1)])
                .areas(f.area());

        let block = panel("devtator", false)
            .title_top(Line::from(muted(harness_label(&self.harness))).right_aligned());
        let width = block.inner(top).width as usize;
        let count = format!("{} / {}", self.filtered.len(), self.entries.len());
        let prompt = spread(
            vec![accent("❯ "), Span::raw(self.query.clone()), accent("▏")],
            vec![muted(count)],
            width,
        );
        f.render_widget(Paragraph::new(prompt).block(block), top);

        if body.width >= WIDE {
            let [list, preview] =
                Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(body);
            self.draw_list(f, list);
            self.draw_preview(f, preview);
        } else {
            self.draw_list(f, body);
        }

        let footer = match &self.warning {
            Some(w) => Line::from(vec![Span::raw(" "), error(w.clone())]),
            None => keys(&[
                ("↵", "abrir"),
                ("→ /", "entrar"),
                ("←", "voltar"),
                ("↑↓", "mover"),
                ("F2", "config"),
                ("esc", if self.query.is_empty() { "sair" } else { "limpar" }),
            ]),
        };
        f.render_widget(Paragraph::new(footer), foot);
    }

    fn draw_list(&mut self, f: &mut Frame, area: Rect) {
        let block = panel(config::display(&self.cwd), true);
        let notice = |spans: Vec<Span<'static>>| Paragraph::new(vec![Line::default(), Line::from(spans)]);
        if self.entries.is_empty() {
            let p = notice(vec![muted("sem subpastas · "), accent("↵"), muted(" abre esta pasta")]);
            return f.render_widget(p.block(block), area);
        }
        if self.filtered.is_empty() {
            let text = format!("nada encontrado para \"{}\" · ", self.query);
            let p = notice(vec![muted(text), accent("esc"), muted(" limpa")]);
            return f.render_widget(p.block(block), area);
        }

        let width = block.inner(area).width.saturating_sub(2) as usize; // 2 = "▌ "
        let selected = self.state.selected();
        let items: Vec<ListItem> = self
            .filtered
            .iter()
            .enumerate()
            .map(|(row, (i, positions))| {
                let entry = &self.entries[*i];
                let base = match selected == Some(row) {
                    true => Style::new().fg(theme::STRONG),
                    false => Style::new(),
                };
                let left = theme::highlighted(&entry.name, positions, base);
                let mut right = Vec::new();
                if entry.recent {
                    right.push(accent("★"));
                }
                if let Some(branch) = &entry.branch {
                    right.push(Span::raw("  "));
                    right.push(muted(truncate(branch, 24)));
                }
                ListItem::new(spread(left, right, width))
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_symbol(accent("▌ "))
            .highlight_style(Style::new().bg(theme::SELECTED_BG));
        f.render_stateful_widget(list, area, &mut self.state);
    }

    fn draw_preview(&self, f: &mut Frame, area: Rect) {
        let Some(path) = self.selected() else {
            return f.render_widget(panel("", false), area);
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let block = panel(name, false);
        // ponytail: lê a pasta a cada desenho; é uma pasta só, cache se um dia pesar
        let subdirs = config::list_subdirs(&path);
        let branch = config::git_branch(&path);
        let room = block.inner(area).height.saturating_sub(2) as usize;

        let mut lines: Vec<Line> = Vec::new();
        if subdirs.is_empty() {
            lines.push(Line::from(muted("sem subpastas")));
        } else if subdirs.len() <= room {
            lines.extend(subdirs.iter().map(|s| Line::from(s.clone())));
        } else {
            let shown = room.saturating_sub(1);
            lines.extend(subdirs.iter().take(shown).map(|s| Line::from(s.clone())));
            lines.push(Line::from(muted(format!("… mais {}", subdirs.len() - shown))));
        }
        lines.push(Line::default());
        let mut summary = plural(subdirs.len(), "pasta", "pastas");
        if let Some(b) = branch {
            summary.push_str(&format!(" · git {b}"));
        }
        lines.push(Line::from(muted(summary)));
        f.render_widget(Paragraph::new(lines).block(block), area);
    }
}

#[cfg(test)]
mod tests {
    use super::{Search, fuzzy};
    use ratatui::crossterm::event::{KeyCode, KeyEvent};

    #[test]
    fn volta_acima_da_base() {
        let tmp = std::env::temp_dir().join(format!("devtator-up-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("a/b")).unwrap();
        let tmp = std::fs::canonicalize(tmp).unwrap();
        let mut s = Search::new(tmp.join("a/b"), "sh".into());
        s.key(KeyEvent::from(KeyCode::Left));
        assert_eq!(s.cwd, tmp.join("a"));
        assert_eq!(s.selected(), Some(tmp.join("a/b"))); // volta com a pasta de onde veio selecionada
        for _ in 0..64 {
            s.key(KeyEvent::from(KeyCode::Left));
        }
        assert_eq!(s.cwd, std::path::PathBuf::from("/")); // para na raiz, sem travar
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn busca_fuzzy() {
        // c(0) + salto até f(3) = 2 + salto até l(4) = 0
        assert_eq!(fuzzy("cfl", "confluenti"), Some((2, vec![0, 3, 4])));
        assert!(fuzzy("CONFL", "confluenti").is_some());
        assert_eq!(fuzzy("xyz", "confluenti"), None);
        assert_eq!(fuzzy("lfc", "confluenti"), None); // ordem importa
        assert_eq!(fuzzy("", "qualquer"), Some((0, vec![])));
        assert!(fuzzy("conf", "confluenti").unwrap().0 < fuzzy("conf", "meu-conf").unwrap().0);
        assert!(fuzzy("api", "api").unwrap().0 < fuzzy("api", "a-p-i").unwrap().0);
    }
}
