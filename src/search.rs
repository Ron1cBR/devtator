//! Tela de busca: lista de pastas com filtro fuzzy e prévia à direita.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph};

use crate::Action;
use crate::config::{self, Config};
use crate::theme::{SUP, Theme, spread, truncate};

/// Largura mínima para mostrar a prévia ao lado da lista.
const WIDE: u16 = 80;

struct Entry {
    name: String,
    branch: Option<String>,
    recent: bool,
}

pub struct Search {
    base: PathBuf,
    cwd: PathBuf,
    pub recents: Vec<PathBuf>,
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
    pub fn new(base: PathBuf, cfg: &Config) -> Self {
        let mut search = Self {
            cwd: base.clone(),
            base,
            recents: config::load_recents(cfg.max_recents),
            entries: Vec::new(),
            query: String::new(),
            filtered: Vec::new(),
            state: ListState::default(),
            warning: None,
        };
        search.load(cfg, None);
        search
    }

    /// Recarrega a pasta atual com as opções novas (depois do menu de opções).
    pub fn reload(&mut self, cfg: &Config, base: PathBuf) {
        let keep = self.selected().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        if base != self.base {
            self.cwd = base.clone(); // pasta base mudou: recomeça nela
        }
        self.base = base;
        self.recents = config::load_recents(cfg.max_recents);
        self.load(cfg, keep.as_deref());
    }

    /// Lê as subpastas de `cwd` (recentes primeiro) e limpa o filtro.
    fn load(&mut self, cfg: &Config, select: Option<&str>) {
        let mut entries: Vec<Entry> = config::list_subdirs(&self.cwd, cfg.show_hidden)
            .into_iter()
            .map(|name| {
                let path = self.cwd.join(&name);
                Entry {
                    branch: if cfg.show_git_branch { config::git_branch(&path) } else { None },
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

    fn enter(&mut self, cfg: &Config) {
        if let Some(path) = self.selected() {
            self.cwd = path;
            self.load(cfg, None);
        }
    }

    fn up(&mut self, cfg: &Config) {
        if self.cwd.parent().is_none() {
            return; // já está na raiz /
        }
        let child = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
        self.cwd.pop();
        self.load(cfg, child.as_deref());
    }

    fn step(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let row = self.state.selected().unwrap_or(0) as isize;
        self.state.select(Some((row + delta).rem_euclid(len) as usize));
    }

    pub fn key(&mut self, key: KeyEvent, cfg: &Config) -> Action {
        self.warning = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refilter();
            }
            KeyCode::Esc => return Action::Quit,
            KeyCode::F(2) => return Action::OpenOptions,
            KeyCode::Char('g') if ctrl => return Action::OpenOptions,
            KeyCode::Enter => {
                let dir = self.selected().or_else(|| self.entries.is_empty().then(|| self.cwd.clone()));
                if let Some(dir) = dir {
                    if config::is_installed(&cfg.harness) {
                        return Action::Open(dir);
                    }
                    let prog = config::program(&cfg.harness).unwrap_or("harness");
                    self.warning = Some(format!("✗ {prog} não encontrado no PATH · F2 opções"));
                }
            }
            KeyCode::Right | KeyCode::Char('/') => self.enter(cfg),
            KeyCode::Left => self.up(cfg),
            KeyCode::Backspace if self.query.is_empty() => self.up(cfg),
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

    pub fn draw(&mut self, f: &mut Frame, t: &Theme, cfg: &Config, notice: Option<&str>) {
        let area = f.area();
        t.fill(f, area);
        let [top, body] = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(area);

        // ¹busca: campo, contador e teclas na borda de baixo
        let buttons: &[(&str, &str)] = &[
            ("↵", "abrir"),
            ("→", "entrar"),
            ("←", "voltar"),
            ("F2", "opções"),
            ("esc", if self.query.is_empty() { "sair" } else { "limpar" }),
        ];
        let mut block = t
            .panel(t.box_search)
            .title_top(t.edge(t.box_search, vec![t.heading(SUP[0], "busca")], false))
            .title_top(t.edge(t.box_search, vec![vec![t.span(t.muted, harness_label(&cfg.harness))]], true));
        block = match (&self.warning, notice) {
            (Some(w), _) => block.title_bottom(t.edge(t.box_search, vec![vec![t.span(t.error, w.clone())]], false)),
            (None, Some(n)) => block.title_bottom(t.edge(t.box_search, vec![vec![t.span(t.warn, n.to_string())]], false)),
            (None, None) => block.title_bottom(t.buttons(t.box_search, buttons)),
        };
        let width = block.inner(top).width as usize;
        let count = format!("{} / {}", self.filtered.len(), self.entries.len());
        let prompt = spread(
            vec![t.span(t.accent, "❯ "), Span::raw(self.query.clone()), t.span(t.accent, "▏")],
            vec![t.span(t.muted, count)],
            width,
        );
        f.render_widget(Paragraph::new(prompt).block(block), top);

        if cfg.show_preview && body.width >= WIDE {
            let [list, preview] =
                Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(body);
            self.draw_list(f, list, t);
            self.draw_preview(f, preview, t, cfg);
        } else {
            self.draw_list(f, body, t);
        }
    }

    fn draw_list(&mut self, f: &mut Frame, area: Rect, t: &Theme) {
        let path = truncate(&config::display(&self.cwd), (area.width as usize).saturating_sub(18));
        let block = t.panel(t.box_list).title_top(t.edge(
            t.box_list,
            vec![t.heading(SUP[1], "projetos"), vec![t.span(t.muted, path)]],
            false,
        ));
        let message = |spans: Vec<Span<'static>>| Paragraph::new(vec![Line::default(), Line::from(spans)]);
        if self.entries.is_empty() {
            let p = message(vec![t.span(t.muted, "sem subpastas · "), t.span(t.accent, "↵"), t.span(t.muted, " abre esta pasta")]);
            return f.render_widget(p.block(block), area);
        }
        if self.filtered.is_empty() {
            let text = format!("nada encontrado para \"{}\" · ", self.query);
            let p = message(vec![t.span(t.muted, text), t.span(t.accent, "esc"), t.span(t.muted, " limpa")]);
            return f.render_widget(p.block(block), area);
        }

        let width = block.inner(area).width.saturating_sub(1) as usize; // 1 = "▌"
        let selected = self.state.selected();
        let items: Vec<ListItem> = self
            .filtered
            .iter()
            .enumerate()
            .map(|(row, (i, positions))| {
                let entry = &self.entries[*i];
                let base = match selected == Some(row) {
                    true => Style::new().fg(t.selected_fg),
                    false => Style::new(),
                };
                let left = t.highlighted(&entry.name, positions, base);
                let mut right = Vec::new();
                if entry.recent {
                    right.push(t.span(t.accent, "★"));
                }
                if let Some(branch) = &entry.branch {
                    right.push(Span::raw("  "));
                    right.push(t.span(t.muted, truncate(branch, 24)));
                }
                ListItem::new(spread(left, right, width))
            })
            .collect();

        let list = List::new(items)
            .block(block)
            .highlight_symbol(t.span(t.accent, "▌"))
            .highlight_style(Style::new().bg(t.selected_bg));
        f.render_stateful_widget(list, area, &mut self.state);
    }

    fn draw_preview(&self, f: &mut Frame, area: Rect, t: &Theme, cfg: &Config) {
        let heading = t.heading(SUP[2], "prévia");
        let Some(path) = self.selected() else {
            let block = t.panel(t.box_preview).title_top(t.edge(t.box_preview, vec![heading], false));
            return f.render_widget(block, area);
        };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let block = t.panel(t.box_preview).title_top(t.edge(
            t.box_preview,
            vec![heading, vec![t.span(t.muted, truncate(&name, 30))]],
            false,
        ));
        let inner = block.inner(area);
        let width = inner.width as usize;
        let room = inner.height.saturating_sub(2) as usize; // linha vazia + resumo

        // ponytail: lê a pasta e o .git/HEAD das subpastas a cada desenho; cache se um dia pesar
        let subdirs = config::list_subdirs(&path, cfg.show_hidden);
        let branch_of = |name: &str| match cfg.show_git_branch {
            true => config::git_branch(&path.join(name)),
            false => None,
        };
        let line = |name: &String| {
            let right = branch_of(name).map(|b| vec![t.span(t.muted, truncate(&b, 24))]).unwrap_or_default();
            spread(vec![Span::raw(name.clone())], right, width)
        };

        let mut lines: Vec<Line> = Vec::new();
        if subdirs.is_empty() {
            lines.push(Line::from(t.span(t.muted, "sem subpastas")));
        } else if subdirs.len() <= room {
            lines.extend(subdirs.iter().map(line));
        } else {
            let shown = room.saturating_sub(1);
            lines.extend(subdirs.iter().take(shown).map(line));
            lines.push(Line::from(t.span(t.muted, format!("… mais {}", subdirs.len() - shown))));
        }
        lines.push(Line::default());
        let mut summary = plural(subdirs.len(), "pasta", "pastas");
        if let Some(b) = cfg.show_git_branch.then(|| config::git_branch(&path)).flatten() {
            summary.push_str(&format!(" · git {b}"));
        }
        lines.push(Line::from(t.span(t.muted, summary)));
        f.render_widget(Paragraph::new(lines).block(block), area);
    }
}

#[cfg(test)]
mod tests {
    use super::{Search, fuzzy};
    use crate::config::Config;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};

    #[test]
    fn volta_acima_da_base() {
        let tmp = std::env::temp_dir().join(format!("devtator-up-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("a/b")).unwrap();
        let tmp = std::fs::canonicalize(tmp).unwrap();
        let cfg = Config { max_recents: 0, ..Config::default() };
        let mut s = Search::new(tmp.join("a/b"), &cfg);
        s.key(KeyEvent::from(KeyCode::Left), &cfg);
        assert_eq!(s.cwd, tmp.join("a"));
        assert_eq!(s.selected(), Some(tmp.join("a/b"))); // volta com a pasta de onde veio selecionada
        for _ in 0..64 {
            s.key(KeyEvent::from(KeyCode::Left), &cfg);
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
