//! Tela de busca no layout Paleta: uma caixa centralizada, com a busca em cima e a lista embaixo.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::Action;
use crate::config::{self, Config};
use crate::theme::{Theme, pad};

struct Entry {
    name: String,
    branch: Option<String>,
}

pub struct Search {
    base: PathBuf,
    cwd: PathBuf,
    pub recents: Vec<PathBuf>,
    entries: Vec<Entry>,
    query: String,
    /// Índice em `entries` + posições das letras que casaram com a busca.
    filtered: Vec<(usize, Vec<usize>)>,
    selected: Option<usize>,
    /// Primeira linha visível da lista, para a seleção nunca sair da tela.
    offset: usize,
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

/// Nome do programa do harness, para o canto da caixa. Ex.: `claude`.
pub fn harness_name(cmd: &str) -> String {
    let prog = config::program(cmd).unwrap_or("harness");
    Path::new(prog).file_name().and_then(|n| n.to_str()).unwrap_or(prog).to_string()
}

/// Largura da caixa: ocupa terminais estreitos inteiros e fica entre 64 e 88 colunas nos largos.
pub fn box_width(cols: u16) -> u16 {
    if cols < 64 { cols } else { cols.saturating_sub(16).clamp(64, 88) }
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
            selected: None,
            offset: 0,
        };
        search.load(cfg, None);
        search
    }

    /// Recarrega a pasta atual com as opções novas (depois das opções).
    pub fn reload(&mut self, cfg: &Config, base: PathBuf) {
        let keep = self.selected_path().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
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
            .map(|name| Entry {
                branch: if cfg.show_git_branch { config::git_branch(&self.cwd.join(&name)) } else { None },
                name,
            })
            .collect();
        // ponytail: recentes só sobem para o topo; a coluna "aberto há" da proposta precisa guardar a hora
        entries.sort_by_key(|e| {
            let path = self.cwd.join(&e.name);
            self.recents.iter().position(|r| *r == path).unwrap_or(usize::MAX)
        });
        self.entries = entries;
        self.query.clear();
        self.refilter();
        if let Some(name) = select {
            if let Some(row) = self.filtered.iter().position(|(i, _)| self.entries[*i].name == name) {
                self.selected = Some(row);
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
        self.selected = if self.filtered.is_empty() { None } else { Some(0) };
        self.offset = 0;
    }

    fn selected_path(&self) -> Option<PathBuf> {
        let row = self.selected?;
        Some(self.cwd.join(&self.entries[self.filtered[row].0].name))
    }

    fn enter(&mut self, cfg: &Config) {
        if let Some(path) = self.selected_path() {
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
        let row = self.selected.unwrap_or(0) as isize;
        self.selected = Some((row + delta).rem_euclid(len) as usize);
    }

    pub fn key(&mut self, key: KeyEvent, cfg: &Config) -> Action {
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
                let dir = self.selected_path().or_else(|| self.entries.is_empty().then(|| self.cwd.clone()));
                // harness ausente: o aviso embaixo da caixa já explica, Enter não faz nada
                if let Some(dir) = dir.filter(|_| config::is_installed(&cfg.harness)) {
                    return Action::Open(dir);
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

    /// Mensagem no lugar da lista: pasta sem subpastas ou nada encontrado.
    fn message(&self, t: &Theme, cfg: &Config) -> Vec<Vec<Span<'static>>> {
        let parent = self.cwd.parent().map(|p| config::display(p));
        let mut lines = vec![vec![]];
        if self.entries.is_empty() {
            let name = self.cwd.file_name().map_or("/".into(), |n| n.to_string_lossy().into_owned());
            lines.push(vec![t.span(t.muted, "Nenhuma subpasta aqui.")]);
            lines.push(vec![]);
            lines.push(vec![t.span(t.fg, "enter"), t.span(t.muted, format!(" abre o {} em {name}", harness_name(&cfg.harness)))]);
            if let Some(p) = parent {
                lines.push(vec![t.span(t.fg, "←"), t.span(t.muted, format!(" volta para {p}"))]);
            }
        } else {
            lines.push(vec![t.span(t.muted, "Nada encontrado para "), t.bold(self.query.clone())]);
            lines.push(vec![]);
            lines.push(vec![t.span(t.fg, "esc"), t.span(t.muted, " limpa o filtro")]);
            if let Some(p) = parent {
                lines.push(vec![t.span(t.fg, "←"), t.span(t.muted, format!(" sobe para {p}"))]);
            }
        }
        lines
    }

    pub fn draw(&mut self, f: &mut Frame, t: &Theme, cfg: &Config, warning: Option<&str>) {
        let area = f.area();
        t.fill(f, area);
        let w = box_width(area.width);
        // 1 de margem em cima + 4 da caixa (bordas, busca, divisória) + teclas + aviso
        let rows = area.height.saturating_sub(7).max(1) as usize;
        let h = (rows as u16 + 4).min(area.height.saturating_sub(1));
        let rect = Rect { x: area.x + (area.width - w) / 2, y: area.y + 1.min(area.height), width: w, height: h };
        if rect.height < 4 {
            return; // terminal pequeno demais para a caixa
        }
        let inner_w = w.saturating_sub(2) as usize;
        let cw = inner_w.saturating_sub(2); // largura do conteúdo, sem a marca e a folga

        let installed = config::is_installed(&cfg.harness);
        let name = harness_name(&cfg.harness);
        let path = crate::theme::truncate(&config::display(&self.cwd), cw.saturating_sub(name.chars().count() + 6));
        let block = t
            .panel(t.line)
            .title_top(t.title(vec![t.bold(path)]))
            .title_top(t.title_right(vec![t.span(if installed { t.accent } else { t.warn }, name.clone())]));
        f.render_widget(block, rect);

        let line_at = |f: &mut Frame, y: u16, line: Line| {
            f.render_widget(Paragraph::new(line), Rect { x: rect.x + 1, y, width: rect.width - 2, height: 1 });
        };

        // busca
        let mut left = vec![t.span(t.accent, "› "), t.bold(self.query.clone()), Span::raw(" ")];
        if self.query.is_empty() {
            left.push(t.span(t.muted, " digite para filtrar"));
        }
        let count = format!("{} / {}", self.filtered.len(), self.entries.len());
        line_at(f, rect.y + 1, t.item(false, left, vec![t.span(t.muted, count)], inner_w));
        let qw = self.query.chars().count() as u16;
        f.set_cursor_position((rect.x + 4 + qw.min(cw as u16), rect.y + 1));
        t.divider(f, rect, rect.y + 2);

        // lista
        let rows = (rect.height - 4) as usize;
        if self.filtered.is_empty() {
            for (i, spans) in self.message(t, cfg).into_iter().take(rows).enumerate() {
                line_at(f, rect.y + 3 + i as u16, t.item(false, spans, vec![], inner_w));
            }
        } else {
            let sel = self.selected.unwrap_or(0);
            if sel < self.offset {
                self.offset = sel;
            } else if sel >= self.offset + rows {
                self.offset = sel + 1 - rows;
            }
            let bw = (cw / 4).clamp(10, 18);
            for (i, (idx, pos)) in self.filtered.iter().enumerate().skip(self.offset).take(rows) {
                let entry = &self.entries[*idx];
                let is_sel = i == sel;
                let left = t.highlighted(&entry.name, pos, t.name_style(is_sel));
                let right = match &entry.branch {
                    Some(b) => vec![t.span(t.muted, pad(b, bw))],
                    None => vec![],
                };
                line_at(f, rect.y + 3 + (i - self.offset) as u16, t.item(is_sel, left, right, inner_w));
            }
        }

        // teclas e aviso embaixo da caixa
        let below = |f: &mut Frame, dy: u16, line: Line| {
            let y = rect.bottom() + dy;
            if y < area.bottom() {
                f.render_widget(Paragraph::new(line), Rect { x: rect.x + 2, y, width: rect.width - 2, height: 1 });
            }
        };
        let esc = if self.query.is_empty() { "sair" } else { "limpar" };
        below(f, 0, t.keys(&[("enter", "abrir"), ("→", "entrar"), ("←", "voltar"), ("esc", esc), ("f2", "opções")]));
        let note = match (installed, warning) {
            (false, _) => Some(Line::from(vec![
                t.span(t.warn, format!("! {name} não encontrado no PATH. ")),
                t.span(t.fg, "f2"),
                t.span(t.muted, " troca o harness"),
            ])),
            (true, Some(w)) => Some(Line::from(t.span(t.warn, format!("! {w}")))),
            (true, None) => None,
        };
        if let Some(note) = note {
            below(f, 1, note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Search, box_width, fuzzy};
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
        assert_eq!(s.selected_path(), Some(tmp.join("a/b"))); // volta com a pasta de onde veio selecionada
        for _ in 0..64 {
            s.key(KeyEvent::from(KeyCode::Left), &cfg);
        }
        assert_eq!(s.cwd, std::path::PathBuf::from("/")); // para na raiz, sem travar
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn largura_da_caixa() {
        // os três tamanhos da proposta: 60, 80 e 128 colunas
        assert_eq!(box_width(60), 60);
        assert_eq!(box_width(80), 64);
        assert_eq!(box_width(128), 88);
        assert_eq!(box_width(20), 20);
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
