//! Tela de busca: o nome e a pasta atual, o campo, as últimas conversas e a lista de pastas.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;

use crate::Action;
use crate::config::{self, Config};
use crate::input;
use crate::letters::{self, put};
use crate::talks::{self, Talk};
use crate::theme::{Theme, mix, truncate};

/// Colunas da branch, à direita.
const BRANCH: u16 = 16;
/// Colunas do tempo e da pasta de uma conversa, à direita.
const AGO: u16 = 9;
const PLACE: u16 = 19;
/// Linhas por passo da roda do mouse.
const STEP: isize = 3;
/// Pastas que precisam caber na tela para as conversas aparecerem.
const MIN_FOLDERS: u16 = 4;

struct Entry {
    /// Caminho a partir da pasta atual. Ex.: `api` ou `grupo/api`.
    path: String,
    /// Lida só quando a linha aparece na tela. None = ainda não lida.
    branch: Option<Option<String>>,
}

fn entries(paths: Vec<String>) -> Vec<Entry> {
    paths.into_iter().map(|path| Entry { path, branch: None }).collect()
}

pub struct Search {
    base: PathBuf,
    cwd: PathBuf,
    /// Subpastas diretas: a lista sem filtro.
    entries: Vec<Entry>,
    /// Subpastas em vários níveis: a lista com filtro. Lida uma vez, na primeira letra.
    deep: Option<Vec<Entry>>,
    query: String,
    /// Índice em `list()` + posições das letras que casaram com a busca.
    filtered: Vec<(usize, Vec<usize>)>,
    selected: Option<usize>,
    /// Primeira linha visível da lista, para a seleção nunca sair da tela.
    offset: usize,
    /// Últimas conversas, e a selecionada. None = a seleção está nas pastas.
    talks: Vec<Talk>,
    talk: Option<usize>,
    /// O que coube no último desenho.
    areas: Areas,
}

/// Onde ficou cada parte no último desenho, para o mouse.
struct Areas {
    /// As conversas cabem na tela?
    room: bool,
    x: u16,
    right: u16,
    /// Linha da primeira conversa, e da primeira pasta.
    talks: u16,
    list: u16,
    rows: u16,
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

impl Search {
    pub fn new(base: PathBuf, harness: &str) -> Self {
        let mut search = Self {
            talks: talks::last(harness, &base),
            talk: None,
            areas: Areas { room: true, x: 0, right: 0, talks: 0, list: 0, rows: 0 },
            cwd: base.clone(),
            base,
            entries: Vec::new(),
            deep: None,
            query: String::new(),
            filtered: Vec::new(),
            selected: None,
            offset: 0,
        };
        search.load(None);
        search
    }

    /// Recarrega a pasta atual com as opções novas (depois das opções).
    pub fn reload(&mut self, base: PathBuf, harness: &str) {
        let row = self.selected.filter(|_| self.talk.is_none());
        let keep = row.map(|row| self.list()[self.filtered[row].0].path.clone());
        self.talks = talks::last(harness, &base);
        if base != self.base {
            self.cwd = base.clone(); // pasta base mudou: recomeça nela
        }
        self.base = base;
        self.load(keep.as_deref());
    }

    /// Lê as subpastas de `cwd` em ordem alfabética e limpa o filtro.
    fn load(&mut self, select: Option<&str>) {
        self.entries = entries(config::list_subdirs(&self.cwd));
        self.deep = None;
        self.query.clear();
        self.refilter();
        if let Some(name) = select {
            if let Some(row) = self.filtered.iter().position(|(i, _)| self.entries[*i].path == name) {
                (self.selected, self.talk) = (Some(row), None);
            }
        }
    }

    /// Quantas conversas estão na tela: só na pasta base e sem busca.
    fn shown(&self) -> usize {
        let on = self.areas.room && self.query.is_empty() && self.cwd == self.base;
        if on { self.talks.len() } else { 0 }
    }

    /// A lista em uso: subpastas diretas sem filtro, todos os níveis com filtro.
    fn list(&self) -> &[Entry] {
        match &self.deep {
            Some(deep) if !self.query.is_empty() => deep,
            _ => &self.entries,
        }
    }

    fn refilter(&mut self) {
        if !self.query.is_empty() && self.deep.is_none() {
            self.deep = Some(entries(config::find_subdirs(&self.cwd)));
        }
        let mut hits = self.matches(true);
        if hits.is_empty() {
            hits = self.matches(false);
        }
        // estável: no empate, o nome exato vem antes; depois as mais rasas, em ordem alfabética
        let exact = |i: usize| {
            let path = &self.list()[i].path;
            path[path.rfind('/').map_or(0, |b| b + 1)..].chars().count() == self.query.chars().count()
        };
        hits.sort_by_key(|h| (h.0, !exact(h.1)));
        self.filtered = hits.into_iter().map(|(_, i, pos)| (i, pos)).collect();
        self.selected = if self.filtered.is_empty() { None } else { Some(0) };
        self.offset = 0;
        self.talk = (self.shown() > 0).then_some(0);
    }

    /// (pontuação, índice, posições no caminho) do que casa com o filtro,
    /// comparando só o nome da pasta ou o caminho inteiro.
    fn matches(&self, by_name: bool) -> Vec<(usize, usize, Vec<usize>)> {
        let hit = |(i, e): (usize, &Entry)| {
            let start = if by_name { e.path.rfind('/').map_or(0, |b| b + 1) } else { 0 };
            let (score, mut pos) = fuzzy(&self.query, &e.path[start..])?;
            let skipped = e.path[..start].chars().count();
            pos.iter_mut().for_each(|p| *p += skipped);
            Some((score, i, pos))
        };
        self.list().iter().enumerate().filter_map(hit).collect()
    }

    fn selected_path(&self) -> Option<PathBuf> {
        let row = self.selected?;
        Some(self.cwd.join(&self.list()[self.filtered[row].0].path))
    }

    fn enter(&mut self) {
        if let Some(path) = self.selected_path() {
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

    /// Linhas em que a seleção pode ficar: as conversas e, depois, as pastas.
    fn len(&self) -> usize {
        self.shown() + self.filtered.len()
    }

    fn row(&self) -> usize {
        self.talk.unwrap_or(self.shown() + self.selected.unwrap_or(0))
    }

    fn select(&mut self, row: usize) {
        let shown = self.shown();
        self.talk = (row < shown).then_some(row);
        // com a seleção nas conversas, a lista de pastas fica no começo
        self.selected = (!self.filtered.is_empty()).then(|| row.saturating_sub(shown));
    }

    fn step(&mut self, delta: isize) {
        if self.len() > 0 {
            self.select((self.row() as isize + delta).rem_euclid(self.len() as isize) as usize);
        }
    }

    /// Enter ou clique: volta para a conversa, ou abre a pasta. Sem o harness instalado não faz nada:
    /// o aviso embaixo já explica.
    fn open(&mut self, cfg: &Config) -> Action {
        if !config::is_installed(&cfg.harness) {
            return Action::None;
        }
        let Some(talk) = self.talk.and_then(|i| self.talks.get(i)) else {
            let dir = self.selected_path().or_else(|| self.entries.is_empty().then(|| self.cwd.clone()));
            return dir.map_or(Action::None, |dir| Action::Open(dir, cfg.harness.clone()));
        };
        if talks::is_open(&talk.id) {
            // foi aberta em outra janela depois que esta tela apareceu
            self.talks = talks::last(&cfg.harness, &self.base);
            self.select(0);
            return Action::None;
        }
        Action::Open(talk.dir.clone(), talks::resume(&cfg.harness, &talk.id))
    }

    pub fn mouse(&mut self, ev: MouseEvent, cfg: &Config) -> Action {
        let last = self.len().saturating_sub(1);
        match ev.kind {
            MouseEventKind::ScrollDown if self.len() > 0 => {
                self.select(self.row().saturating_add_signed(STEP).min(last));
            }
            MouseEventKind::ScrollUp if self.len() > 0 => self.select(self.row().saturating_add_signed(-STEP)),
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(row) = self.row_at(ev.column, ev.row) {
                    self.select(row);
                    return self.open(cfg);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// A linha da seleção que está em (x, y).
    fn row_at(&self, x: u16, y: u16) -> Option<usize> {
        let Areas { x: left, right, talks, list, rows, .. } = self.areas;
        let shown = self.shown();
        if !(left..right).contains(&x) {
            return None;
        }
        if (talks..talks + shown as u16).contains(&y) {
            return Some((y - talks) as usize);
        }
        let row = shown + self.offset + (y.checked_sub(list).filter(|y| *y < rows)?) as usize;
        (row < self.len()).then_some(row)
    }

    pub fn key(&mut self, key: KeyEvent, cfg: &Config) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc if !self.query.is_empty() => {
                self.query.clear();
                self.refilter();
            }
            KeyCode::Esc | KeyCode::F(2) => return Action::Menu,
            KeyCode::Enter => return self.open(cfg),
            KeyCode::Right | KeyCode::Char('/') if self.talk.is_some() => {} // conversa não tem subpasta
            KeyCode::Right | KeyCode::Char('/') => self.enter(),
            KeyCode::Left => self.up(),
            _ if input::erases_word(key) => {
                let start = self.query.trim_end().rfind(' ').map_or(0, |i| i + 1);
                self.query.truncate(start);
                self.refilter();
            }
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

    /// `eye`: o cursor está aceso.
    pub fn draw(&mut self, buf: &mut Buffer, t: &Theme, cfg: &Config, warning: Option<&str>, eye: bool) {
        let area = buf.area;
        let w = area.width.saturating_sub(6).clamp(1, letters::WIDTH);
        let x = letters::center(area, w);
        // terminal baixo: sem espaços, para sobrar lista
        let tall = area.height >= 16;
        let (top, field, mut list) = if tall { (2, 4, 6) } else { (0, 1, 2) };
        let below = if tall { 4 } else { 2 };

        // as conversas ficam entre o campo e as pastas, com um título em cada parte
        let block = self.talks.len() as u16 + 3;
        self.areas.room = tall && area.height >= list + block + MIN_FOLDERS + below;
        self.talk = self.talk.filter(|_| self.areas.room);
        let shown = self.shown();
        self.areas.talks = list + 1;
        if shown > 0 {
            put(buf, x, list, t.span(t.muted, "continuar"));
            self.draw_talks(buf, t, x, w);
            list += block;
            put(buf, x, list - 1, t.span(t.muted, "pastas"));
        }

        let mut head = vec![t.strong(t.accent, letters::NAME)];
        let room = (w as usize).saturating_sub(letters::NAME.len() + 2);
        head.push(t.span(t.muted, format!("  {}", truncate(&config::display(&self.cwd), room))));
        put(buf, x, top, Line::from(head));

        // o campo: se não couber, mostra o fim do texto
        let typed = !self.query.is_empty();
        let skip = (self.query.chars().count() + 1).saturating_sub(w as usize);
        let mut line = Line::from(t.strong(t.accent, self.query.chars().skip(skip).collect::<String>()));
        line.push_span(t.span(t.accent, if eye { "█" } else { " " }));
        if !typed {
            line.push_span(t.span(t.muted, "digite para buscar"));
        }
        put(buf, x, field, line);

        // a lista
        let name = harness_name(&cfg.harness);
        let rows = area.height.saturating_sub(list + below) as usize;
        self.areas = Areas { x: x.saturating_sub(2), right: x + w, list, rows: rows as u16, ..self.areas };
        if self.filtered.is_empty() {
            let text = if self.entries.is_empty() { "nenhuma subpasta aqui" } else { "nada com esse nome por aqui" };
            put(buf, x, list, t.span(t.muted, text));
        } else if rows > 0 {
            let sel = self.selected.unwrap_or(0);
            self.offset = self.offset.min(sel).max((sel + 1).saturating_sub(rows));
            let entries = match &mut self.deep {
                Some(deep) if !self.query.is_empty() => deep,
                _ => &mut self.entries,
            };
            for (y, (i, (idx, pos))) in (list..).zip(self.filtered.iter().enumerate().skip(self.offset).take(rows)) {
                let entry = &mut entries[*idx];
                let is_sel = i == sel && self.talk.is_none();
                // quanto mais longe da seleção, mais apagado
                let far = i.abs_diff(sel).div_ceil(2).min(4);
                let style = match is_sel {
                    true => Style::new().fg(t.accent).add_modifier(Modifier::BOLD),
                    false => Style::new().fg(mix(t.fg, t.muted, far.saturating_sub(1) as f32 * 0.25)),
                };
                if is_sel {
                    put(buf, x.saturating_sub(2), y, t.strong(t.accent, "›"));
                }
                let mut room = w;
                if w > BRANCH * 2 {
                    let dir = self.cwd.join(&entry.path);
                    if let Some(b) = entry.branch.get_or_insert_with(|| config::git_branch(&dir)) {
                        room = w - BRANCH - 2;
                        let color = if is_sel { t.fg } else { t.muted };
                        put(buf, x + w - BRANCH, y, t.span(color, truncate(b, BRANCH as usize)));
                    }
                }
                put(buf, x, y, t.path(&entry.path, pos, style, room as usize));
            }
            let more = self.filtered.len().saturating_sub(self.offset + rows);
            if more > 0 && tall {
                put(buf, x, list + rows as u16, t.span(t.muted, format!("mais {more}")));
            }
        }

        // dica e aviso
        let open = format!("no {name}");
        let mut keys = match self.talk {
            Some(_) => vec![("enter", "continua a conversa"), ("↓", "pastas")],
            None => vec![("enter abre", open.as_str())],
        };
        if !self.entries.is_empty() && self.talk.is_none() {
            keys.push(("→", "entra"));
        }
        if !typed && self.cwd != self.base {
            keys.push(("←", "volta"));
        }
        keys.push(("esc", if typed { "limpa" } else { "menu" }));
        let bottom = area.height.saturating_sub(1);
        put(buf, x, if tall { bottom - 1 } else { bottom }, t.keys(&keys));
        let note = match config::is_installed(&cfg.harness) {
            false => Some(format!("{name} não encontrado no PATH. Troque em options, no menu")),
            true => warning.map(str::to_string),
        };
        if let Some(note) = note {
            if !tall {
                letters::blank(buf, t, ratatui::layout::Rect { x, y: bottom, width: w, height: 1 });
            }
            put(buf, x, bottom, t.span(t.warn, truncate(&note, w as usize)));
        }
    }

    /// Nome, pasta e há quanto tempo. Em terminal estreito a pasta sai.
    fn draw_talks(&self, buf: &mut Buffer, t: &Theme, x: u16, w: u16) {
        let now = SystemTime::now();
        let place = if w >= 60 { PLACE + 2 } else { 0 };
        let room = w.saturating_sub(AGO + 2 + place);
        for (y, (i, talk)) in (self.areas.talks..).zip(self.talks.iter().enumerate()) {
            let on = self.talk == Some(i);
            let name = truncate(&talk.name, room as usize);
            if on {
                put(buf, x.saturating_sub(2), y, t.strong(t.accent, "›"));
            }
            put(buf, x, y, if on { t.strong(t.accent, name) } else { t.span(t.fg, name) });
            let color = if on { t.fg } else { t.muted };
            if place > 0 {
                let dir = talk.dir.strip_prefix(&self.base).ok().filter(|d| !d.as_os_str().is_empty());
                let dir = dir.unwrap_or(&talk.dir).display().to_string();
                put(buf, x + room + 2, y, t.path(&dir, &[], Style::new().fg(color), PLACE as usize));
            }
            let ago = Line::from(t.span(color, talk.ago(now)));
            put(buf, (x + w).saturating_sub(ago.width() as u16), y, ago);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Buffer, KeyModifiers, MouseButton, MouseEvent, MouseEventKind, Search, fuzzy};
    use crate::Action;
    use crate::talks::Talk;
    use crate::config::Config;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};

    #[test]
    fn volta_acima_da_base() {
        let tmp = std::env::temp_dir().join(format!("devtator-up-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("a/b")).unwrap();
        let tmp = std::fs::canonicalize(tmp).unwrap();
        let cfg = Config::default();
        let mut s = Search::new(tmp.join("a/b"), "sh");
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
    fn filtra_em_niveis() {
        let tmp = std::env::temp_dir().join(format!("devtator-deep-{}", std::process::id()));
        for d in ["conflor/loja", "conflor/geo", "zeta/loja", "outra"] {
            std::fs::create_dir_all(tmp.join(d)).unwrap();
        }
        let tmp = std::fs::canonicalize(tmp).unwrap();
        let cfg = Config::default();
        let mut s = Search::new(tmp.clone(), "sh");
        let shown = |s: &Search| -> Vec<String> { s.filtered.iter().map(|(i, _)| s.list()[*i].path.clone()).collect() };
        let typed = |s: &mut Search, text: &str| {
            s.key(KeyEvent::from(KeyCode::Esc), &cfg); // limpa o filtro anterior
            text.chars().for_each(|c| {
                s.key(KeyEvent::from(KeyCode::Char(c)), &cfg);
            });
        };

        assert_eq!(shown(&s), ["conflor", "outra", "zeta"]); // sem filtro: só as diretas
        assert!(s.deep.is_none()); // e nada foi lido além delas
        typed(&mut s, "confl");
        assert_eq!(shown(&s), ["conflor"]); // o nome vale antes do caminho
        typed(&mut s, "confloja");
        assert_eq!(shown(&s), ["conflor/loja"]); // nenhum nome casou: usa o caminho
        typed(&mut s, "loja");
        assert_eq!(shown(&s), ["conflor/loja", "zeta/loja"]);
        assert_eq!(s.filtered[0].1, [8, 9, 10, 11]); // destaque no lugar certo do caminho
        std::fs::create_dir_all(tmp.join("loja-antigo")).unwrap();
        s.deep = None;
        typed(&mut s, "loja");
        assert_eq!(shown(&s), ["conflor/loja", "zeta/loja", "loja-antigo"]); // nome exato antes do mais raso
        s.key(KeyEvent::from(KeyCode::Down), &cfg);
        s.key(KeyEvent::from(KeyCode::Right), &cfg); // entra no resultado
        assert_eq!((s.cwd.clone(), s.query.as_str()), (tmp.join("zeta/loja"), ""));
        s.key(KeyEvent::from(KeyCode::Left), &cfg);
        assert_eq!(s.cwd, tmp.join("zeta")); // ← volta para a pasta de cima dele
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn desenha_em_qualquer_tamanho() {
        let tmp = std::env::temp_dir().join(format!("devtator-draw-{}", std::process::id()));
        for i in 0..30 {
            std::fs::create_dir_all(tmp.join(format!("grupo/projeto-de-nome-comprido-{i:02}"))).unwrap();
        }
        let cfg = Config { harness: "sh".into(), ..Config::default() };
        let t = crate::theme::for_config(&cfg).0;
        let mut s = Search::new(tmp.join("grupo"), "sh");
        for query in ["", "projeto", "um texto grande demais para caber em letras grandes", "xyz"] {
            for (w, h) in [(1, 1), (5, 3), (20, 8), (40, 15), (60, 16), (100, 30), (200, 60)] {
                for _ in 0..3 {
                    s.step(-1); // seleção no fim: a lista rola
                }
                let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, w, h));
                s.draw(&mut buf, &t, &cfg, None, true);
                if w >= 40 && query.is_empty() {
                    let text: String = buf.content.iter().map(|c| c.symbol()).collect();
                    assert!(text.contains('›'), "seleção fora da tela em {w}x{h}");
                }
            }
            s.query = query.into();
            s.refilter();
        }
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn continua_uma_conversa() {
        let tmp = std::env::temp_dir().join(format!("devtator-talks-{}", std::process::id()));
        for i in 0..9 {
            std::fs::create_dir_all(tmp.join(format!("p{i}/sub"))).unwrap();
        }
        let cfg = Config { harness: "sh".into(), ..Config::default() };
        let t = crate::theme::for_config(&cfg).0;
        let mut s = Search::new(tmp.clone(), "sh");
        s.talks = (0..3).map(|i| Talk::fake(i, &format!("Conversa {i}"), tmp.join(format!("p{i}")))).collect();
        s.refilter();
        let draw = |s: &mut Search, w, h| {
            let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, w, h));
            s.draw(&mut buf, &t, &cfg, None, true);
            let line = |y| (0..w).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>();
            (0..h).map(|y| line(y).trim_end().to_string()).collect::<Vec<_>>()
        };
        let press = |s: &mut Search, key| s.key(KeyEvent::from(key), &cfg);
        let mouse = |s: &mut Search, kind, column, row| {
            s.mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }, &cfg)
        };
        let resume = |i: usize| format!("sh --resume aaaaaaaa-0000-4000-8000-{i:012}");
        let click = MouseEventKind::Down(MouseButton::Left);

        // a última já vem escolhida
        let view = draw(&mut s, 80, 30);
        assert_eq!((view[6].trim(), view[11].trim(), view[12].trim()), ("continuar", "pastas", "p0"));
        assert!(view[7].contains("› Conversa 0") && view[7].ends_with("agora") && view[7].contains(" p0 "));
        assert!(matches!(press(&mut s, KeyCode::Enter), Action::Open(dir, cmd) if dir == tmp.join("p0") && cmd == resume(0)));
        press(&mut s, KeyCode::Right);
        assert_eq!(s.cwd, tmp); // conversa não tem subpasta

        // setas e roda passam das conversas para as pastas e voltam
        (0..3).for_each(|_| drop(press(&mut s, KeyCode::Down)));
        assert_eq!((s.talk, s.selected), (None, Some(0)));
        assert!(matches!(press(&mut s, KeyCode::Enter), Action::Open(dir, cmd) if dir == tmp.join("p0") && cmd == "sh"));
        press(&mut s, KeyCode::Up);
        assert_eq!(s.talk, Some(2));
        (0..9).for_each(|_| drop(mouse(&mut s, MouseEventKind::ScrollDown, 1, 1)));
        assert_eq!((s.talk, s.selected), (None, Some(8))); // a roda para no fim, sem dar a volta
        press(&mut s, KeyCode::Down);
        assert_eq!((s.talk, s.selected), (Some(0), Some(0))); // a seta dá

        // clique: numa conversa, numa pasta e fora das duas
        assert!(matches!(mouse(&mut s, click, 20, 8), Action::Open(_, cmd) if cmd == resume(1)));
        assert!(matches!(mouse(&mut s, click, 20, 14), Action::Open(dir, _) if dir == tmp.join("p2")));
        for (x, y) in [(20, 6), (20, 10), (20, 11), (20, 25), (0, 8), (79, 8)] {
            assert!(matches!(mouse(&mut s, click, x, y), Action::None), "clique em {x},{y}");
        }

        // buscando, dentro de uma pasta ou em terminal baixo, só as pastas
        press(&mut s, KeyCode::Char('p'));
        assert_eq!(s.shown(), 0);
        assert!(matches!(press(&mut s, KeyCode::Enter), Action::Open(_, cmd) if cmd == "sh"));
        press(&mut s, KeyCode::Esc);
        assert_eq!(s.talk, Some(0));
        (0..3).for_each(|_| drop(press(&mut s, KeyCode::Down)));
        press(&mut s, KeyCode::Right);
        assert_eq!((s.shown(), &s.cwd), (0, &tmp.join("p0")));
        press(&mut s, KeyCode::Left);
        assert_eq!((s.shown(), s.talk, s.selected), (3, None, Some(0))); // volta na pasta de onde veio
        assert!(!draw(&mut s, 80, 18).iter().any(|l| l.contains("Conversa")));
        assert_eq!((s.shown(), s.talk), (0, None));
        for (w, h) in [(1, 1), (20, 20), (40, 20), (66, 25), (200, 60)] {
            draw(&mut s, w, h);
        }
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn busca_fuzzy() {
        // c(0) + salto até f(3) = 2 + salto até l(4) = 0
        assert_eq!(fuzzy("cfl", "conflor"), Some((2, vec![0, 3, 4])));
        assert!(fuzzy("CONFL", "conflor").is_some());
        assert_eq!(fuzzy("xyz", "conflor"), None);
        assert_eq!(fuzzy("lfc", "conflor"), None); // ordem importa
        assert_eq!(fuzzy("", "qualquer"), Some((0, vec![])));
        assert!(fuzzy("conf", "conflor").unwrap().0 < fuzzy("conf", "meu-conf").unwrap().0);
        assert!(fuzzy("api", "api").unwrap().0 < fuzzy("api", "a-p-i").unwrap().0);
    }
}
