//! Opções (F2). Cada mudança é salva na hora, sem passo de salvar.
//! No primeiro uso é a mesma tela, com os valores padrão e o foco na pasta base.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::Action;
use crate::config::{self, Config, HARNESSES, MAX_RECENTS};
use crate::input::{self, TextInput};
use crate::theme::{self, Theme, pad, truncate};

const WIDTH: u16 = 64;
/// Largura da coluna dos rótulos.
const LABEL: usize = 19;
const MAX_SUGGESTIONS: usize = 5;
const HARNESS_HELP: &str = "Harness que abre na pasta. ←→ troca.\nClaude Code, Codex e Kiro abrem sem pedir permissão.";

enum Item {
    Section(&'static str),
    /// Rótulo e o que a linha edita (chave do Config, ou `command` para o texto do harness).
    Opt(&'static str, &'static str),
}

const ITEMS: [Item; 11] = [
    Item::Section("geral"),
    Item::Opt("pasta base", "base_dir"),
    Item::Opt("harness", "harness"),
    Item::Opt("comando", "command"),
    Item::Opt("recentes no topo", "max_recents"),
    Item::Opt("pastas ocultas", "show_hidden"),
    Item::Opt("branch do git", "show_git_branch"),
    Item::Section("aparência"),
    Item::Opt("tema", "theme"),
    Item::Opt("fundo", "theme_background"),
    Item::Opt("cantos", "rounded_corners"),
];

/// Opções editadas como texto (Enter edita) em vez de ←→.
fn is_text(key: &str) -> bool {
    matches!(key, "base_dir" | "command")
}

fn index_of(key: &str) -> usize {
    ITEMS.iter().position(|i| matches!(i, Item::Opt(_, k) if *k == key)).unwrap_or(1)
}

fn key_at(row: usize) -> &'static str {
    match &ITEMS[row] {
        Item::Opt(_, k) => k,
        Item::Section(_) => "",
    }
}

enum Status {
    Idle,
    Saved,
    Failed(String),
}

pub struct Options {
    pub cfg: Config,
    /// Tema da config em edição: a tela muda de cor na hora.
    pub theme: Theme,
    first: bool,
    row: usize,
    themes: Vec<String>,
    editing: Option<TextInput>,
    pick: usize,
    status: Status,
    /// Por que as opções abriram sozinhas (ex.: pasta base apagada).
    note: Option<String>,
}

impl Options {
    pub fn new(cfg: &Config, first: bool, note: Option<String>) -> Self {
        let start = if first || note.is_some() { "base_dir" } else { "theme" };
        let mut o = Self {
            theme: theme::for_config(cfg).0,
            cfg: cfg.clone(),
            first,
            row: index_of(start),
            themes: theme::names(),
            editing: None,
            pick: 0,
            status: Status::Idle,
            note,
        };
        if start == "base_dir" && config::resolve_dir(&o.cfg.base_dir).is_none() {
            o.start_edit(); // pasta base inválida: já abre editando
        }
        o
    }

    pub fn saved(&mut self) {
        self.status = Status::Saved;
    }

    pub fn fail(&mut self, msg: String) {
        self.status = Status::Failed(msg);
    }

    fn move_row(&mut self, delta: isize) {
        let n = ITEMS.len() as isize;
        let mut r = self.row as isize;
        loop {
            r = (r + delta).rem_euclid(n);
            if matches!(ITEMS[r as usize], Item::Opt(..)) {
                break;
            }
        }
        self.row = r as usize;
    }

    fn value(&self, key: &str) -> String {
        let c = &self.cfg;
        let yes = |b: bool| if b { "sim" } else { "não" }.to_string();
        match key {
            "base_dir" => config::display(&config::expand_home(&c.base_dir)),
            "harness" => HARNESSES
                .iter()
                .find(|(_, cmd)| *cmd == c.harness)
                .map_or_else(|| "outro".to_string(), |(name, _)| name.to_string()),
            "command" => c.harness.clone(),
            "max_recents" if c.max_recents == 0 => "desligado".to_string(),
            "max_recents" => c.max_recents.to_string(),
            "show_hidden" => yes(c.show_hidden),
            "show_git_branch" => yes(c.show_git_branch),
            "theme" => c.theme.clone(),
            "theme_background" => if c.theme_background { "do tema" } else { "do terminal" }.to_string(),
            "rounded_corners" => if c.rounded_corners { "arredondados" } else { "retos" }.to_string(),
            _ => String::new(),
        }
    }

    /// `←` `→` numa opção. Devolve se o valor mudou.
    fn change(&mut self, key: &str, delta: i64) -> bool {
        let c = &mut self.cfg;
        match key {
            "harness" => {
                let n = HARNESSES.len() as i64;
                // comando próprio: → vai para o primeiro da lista, ← para o último
                let i = HARNESSES
                    .iter()
                    .position(|(_, cmd)| *cmd == c.harness)
                    .map_or(if delta > 0 { -1 } else { 0 }, |i| i as i64);
                c.harness = HARNESSES[(i + delta).rem_euclid(n) as usize].1.to_string();
            }
            "max_recents" => {
                let n = (c.max_recents as i64 + delta).clamp(0, MAX_RECENTS as i64) as u32;
                if n == c.max_recents {
                    return false;
                }
                c.max_recents = n;
            }
            "theme" => {
                let n = self.themes.len() as i64;
                let i = self.themes.iter().position(|t| *t == c.theme).unwrap_or(0) as i64;
                c.theme = self.themes[(i + delta).rem_euclid(n) as usize].clone();
            }
            "show_hidden" => c.show_hidden = !c.show_hidden,
            "show_git_branch" => c.show_git_branch = !c.show_git_branch,
            "theme_background" => c.theme_background = !c.theme_background,
            "rounded_corners" => c.rounded_corners = !c.rounded_corners,
            _ => return false,
        }
        true
    }

    /// Avisa o loop principal para salvar, e já aplica o tema na tela.
    fn changed(&mut self) -> Action {
        self.theme = theme::for_config(&self.cfg).0;
        Action::Changed(self.cfg.clone())
    }

    fn start_edit(&mut self) {
        let text = match key_at(self.row) {
            "base_dir" => self.cfg.base_dir.clone(),
            _ => self.cfg.harness.clone(),
        };
        self.editing = Some(TextInput::new(text));
        self.pick = 0;
    }

    /// Esc: no primeiro uso começa a usar (se a pasta base existir); depois, volta para a busca.
    fn leave(&mut self) -> Action {
        if !self.first {
            return Action::Cancel;
        }
        if config::resolve_dir(&self.cfg.base_dir).is_some() {
            return Action::Saved(self.cfg.clone());
        }
        self.row = index_of("base_dir");
        self.status = Status::Failed("a pasta base não existe. Escolha uma para começar.".into());
        self.start_edit();
        Action::None
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.status = Status::Idle;
        if self.editing.is_some() {
            return self.key_edit(key);
        }
        let k = key_at(self.row);
        let delta = match key.code {
            KeyCode::Esc => return self.leave(),
            KeyCode::Up => {
                self.move_row(-1);
                return Action::None;
            }
            KeyCode::Down => {
                self.move_row(1);
                return Action::None;
            }
            KeyCode::Enter if is_text(k) => {
                self.start_edit();
                return Action::None;
            }
            KeyCode::Left => -1,
            KeyCode::Right | KeyCode::Enter => 1,
            _ => return Action::None,
        };
        if self.change(k, delta) { self.changed() } else { Action::None }
    }

    fn key_edit(&mut self, key: KeyEvent) -> Action {
        let base = key_at(self.row) == "base_dir";
        let hidden = self.cfg.show_hidden;
        let Some(ed) = self.editing.as_mut() else { return Action::None };
        let sugg = if base { input::suggestions(ed, hidden) } else { Vec::new() };
        let shown = sugg.len().min(MAX_SUGGESTIONS);
        match key.code {
            KeyCode::Esc => self.editing = None,
            KeyCode::Tab => {
                if let Some((name, _)) = sugg.get(self.pick) {
                    input::accept(ed, name);
                    self.pick = 0;
                }
            }
            KeyCode::Up if shown > 0 => self.pick = (self.pick + shown - 1) % shown,
            KeyCode::Down if shown > 0 => self.pick = (self.pick + 1) % shown,
            KeyCode::Enter if base => match config::resolve_dir(&ed.text) {
                Some(dir) => {
                    self.cfg.base_dir = dir.to_string_lossy().into_owned();
                    self.editing = None;
                    return self.changed();
                }
                // pasta inválida: Enter completa com a sugestão, igual ao Tab
                None => match sugg.get(self.pick) {
                    Some((name, _)) => {
                        input::accept(ed, name);
                        self.pick = 0;
                    }
                    None => self.status = Status::Failed("pasta não existe".into()),
                },
            },
            KeyCode::Enter => {
                let text = ed.text.trim().to_string();
                if text.is_empty() {
                    self.status = Status::Failed("o comando não pode ficar vazio".into());
                    return Action::None;
                }
                self.cfg.harness = text;
                self.editing = None;
                return self.changed();
            }
            _ => {
                if ed.key(key) {
                    self.pick = 0;
                }
            }
        }
        Action::None
    }

    fn value_spans(&self, key: &str, room: usize) -> Vec<Span<'static>> {
        let t = &self.theme;
        let v = truncate(&self.value(key), room.saturating_sub(4));
        match key {
            "base_dir" => return vec![t.bold(v)],
            "command" => return vec![t.span(t.muted, v)],
            _ => {}
        }
        let mut out = vec![t.span(t.muted, "‹ "), t.bold(v), t.span(t.muted, " ›")];
        if key == "harness" {
            match (config::is_installed(&self.cfg.harness), self.first) {
                (false, _) => out.push(t.span(t.warn, "  não encontrado")),
                (true, true) => out.push(t.span(t.ok, "  encontrado")),
                (true, false) => {}
            }
        }
        out
    }

    /// Linhas embaixo da divisória: a ajuda da opção, ou as sugestões enquanto edita.
    fn help(&self, inner_w: usize) -> Vec<Line<'static>> {
        let t = &self.theme;
        let key = key_at(self.row);
        let text = |spans: Vec<Span<'static>>| t.item(false, spans, vec![], inner_w);
        match (&self.editing, key) {
            (Some(ed), "base_dir") => {
                let sugg = input::suggestions(ed, self.cfg.show_hidden);
                let mut lines = input::suggestion_lines(t, &sugg, self.pick, MAX_SUGGESTIONS, inner_w);
                lines.push(text(match config::resolve_dir(&ed.text) {
                    Some(d) => {
                        let n = config::list_subdirs(&d, self.cfg.show_hidden).len();
                        vec![t.span(t.ok, format!("pasta encontrada · {n} subpastas"))]
                    }
                    None => vec![t.span(t.error, "pasta não existe")],
                }));
                lines
            }
            (Some(ed), _) => vec![text(match config::is_installed(&ed.text) {
                true => vec![t.span(t.ok, "encontrado no PATH")],
                false => vec![t.span(t.warn, "não encontrado no PATH")],
            })],
            (None, _) => {
                let desc = match key {
                    "harness" => HARNESS_HELP,
                    "command" => config::desc("harness"),
                    k => config::desc(k),
                };
                let mut lines = desc.lines();
                let mut out = vec![text(vec![Span::raw(lines.next().unwrap_or("").to_string())])];
                out.extend(lines.map(|l| text(vec![t.span(t.muted, l.to_string())])));
                out
            }
        }
    }

    pub fn draw(&self, f: &mut Frame) {
        let t = &self.theme;
        let area = f.area();
        t.fill(f, area);
        let w = WIDTH.min(area.width);
        let inner_w = w.saturating_sub(2) as usize;
        let room = inner_w.saturating_sub(3 + LABEL); // espaço do valor
        let text = |spans: Vec<Span<'static>>| t.item(false, spans, vec![], inner_w);

        // None = divisória ├──┤
        let mut rows: Vec<Option<Line>> = Vec::new();
        if let Some(note) = &self.note {
            rows.push(Some(text(vec![t.span(t.warn, note.clone())])));
            rows.push(Some(Line::default()));
        } else if self.first {
            rows.push(Some(text(vec![Span::raw("Estes são os padrões. Mude o que quiser.")])));
            rows.push(Some(text(vec![t.span(t.muted, "Cada mudança é salva na hora.")])));
            rows.push(Some(Line::default()));
        }
        let mut edit_row = None;
        for (i, item) in ITEMS.iter().enumerate() {
            match item {
                Item::Section(name) => {
                    if i > 0 {
                        rows.push(Some(Line::default()));
                    }
                    rows.push(Some(text(vec![t.span(t.muted, *name)])));
                }
                Item::Opt(label, key) => {
                    let sel = i == self.row;
                    let mut left = vec![Span::raw(" "), t.span(t.fg, pad(label, LABEL))];
                    if sel && self.editing.is_some() {
                        edit_row = Some(rows.len());
                    } else {
                        left.extend(self.value_spans(key, room));
                    }
                    rows.push(Some(t.item(sel, left, vec![], inner_w)));
                }
            }
        }
        rows.push(None);
        rows.extend(self.help(inner_w).into_iter().map(Some));

        let h = (rows.len() as u16 + 2).min(area.height.saturating_sub(1));
        let rect = Rect { x: area.x + (area.width - w) / 2, y: area.y + 1.min(area.height), width: w, height: h };
        if rect.height < 3 {
            return;
        }
        let title = if self.first { "devtator · primeira vez" } else { "opções" };
        let mut block = t.panel(t.line).title_top(t.title(vec![t.bold(title)]));
        match &self.status {
            Status::Saved => block = block.title_top(t.title_right(vec![t.span(t.ok, "salvo")])),
            Status::Failed(_) => block = block.title_top(t.title_right(vec![t.span(t.error, "erro")])),
            Status::Idle => {}
        }
        f.render_widget(block, rect);

        for (i, row) in rows.into_iter().enumerate() {
            let y = rect.y + 1 + i as u16;
            if y + 1 >= rect.bottom() {
                break;
            }
            match row {
                None => t.divider(f, rect, y),
                Some(line) => f.render_widget(Paragraph::new(line), Rect { x: rect.x + 1, y, width: rect.width - 2, height: 1 }),
            }
        }

        // campo em edição, na própria linha da opção, com o cursor do terminal
        if let (Some(ed), Some(r)) = (&self.editing, edit_row) {
            let y = rect.y + 1 + r as u16;
            let x = rect.x + 3 + LABEL as u16;
            let room = rect.right().saturating_sub(x + 2) as usize;
            if y + 1 < rect.bottom() && room > 0 {
                let offset = ed.cursor.saturating_sub(room);
                let visible: String = ed.text.chars().skip(offset).take(room).collect();
                f.render_widget(Paragraph::new(t.bold(visible)), Rect { x, y, width: room as u16 + 1, height: 1 });
                f.set_cursor_position((x + (ed.cursor - offset) as u16, y));
            }
        }

        // teclas e erro embaixo da caixa
        let below = |f: &mut Frame, dy: u16, line: Line| {
            let y = rect.bottom() + dy;
            if y < area.bottom() {
                f.render_widget(Paragraph::new(line), Rect { x: rect.x + 2, y, width: rect.width - 2, height: 1 });
            }
        };
        let keys: &[(&str, &str)] = match (&self.editing, key_at(self.row)) {
            (Some(_), "base_dir") => &[("enter", "confirmar"), ("tab", "completar"), ("↑↓", "sugestão"), ("esc", "cancelar")],
            (Some(_), _) => &[("enter", "confirmar"), ("ctrl+←→", "pular"), ("esc", "cancelar")],
            (None, k) if is_text(k) => &[("↑↓", "escolher"), ("enter", "editar"), ("esc", if self.first { "começar" } else { "voltar" })],
            (None, _) => &[("↑↓", "escolher"), ("←→", "mudar"), ("esc", if self.first { "começar" } else { "voltar" })],
        };
        below(f, 0, t.keys(keys));
        if let Status::Failed(msg) = &self.status {
            below(f, 1, Line::from(t.span(t.error, format!("! {msg}"))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn press(o: &mut Options, code: KeyCode) -> Action {
        o.key(KeyEvent::from(code))
    }

    fn changed(a: Action) -> Config {
        match a {
            Action::Changed(c) => c,
            _ => panic!("a mudança não foi enviada para salvar"),
        }
    }

    #[test]
    fn cada_mudanca_e_salva_na_hora() {
        let mut o = Options::new(&Config::default(), false, None);
        assert_eq!(key_at(o.row), "theme"); // F2 abre no tema
        assert_eq!(changed(press(&mut o, KeyCode::Right)).theme, "devtator-claro");
        press(&mut o, KeyCode::Down); // fundo
        assert!(!changed(press(&mut o, KeyCode::Left)).theme_background);

        press(&mut o, KeyCode::Up); // tema
        press(&mut o, KeyCode::Up); // pula o título "aparência": branch do git
        assert_eq!(key_at(o.row), "show_git_branch");
        press(&mut o, KeyCode::Up); // pastas ocultas
        press(&mut o, KeyCode::Up); // recentes
        for _ in 0..100 {
            press(&mut o, KeyCode::Right);
        }
        assert_eq!(o.cfg.max_recents, MAX_RECENTS);
        assert!(matches!(press(&mut o, KeyCode::Right), Action::None)); // no limite não salva de novo
        assert!(matches!(press(&mut o, KeyCode::Esc), Action::Cancel));
    }

    #[test]
    fn edita_comando_do_harness() {
        let mut o = Options::new(&Config::default(), false, None);
        o.row = index_of("command");
        press(&mut o, KeyCode::Enter); // abre o campo
        assert!(o.editing.is_some());
        o.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)); // apaga tudo
        assert!(matches!(press(&mut o, KeyCode::Enter), Action::None)); // vazio não vale
        for c in "meu-harness --x".chars() {
            press(&mut o, KeyCode::Char(c));
        }
        assert_eq!(changed(press(&mut o, KeyCode::Enter)).harness, "meu-harness --x");
        assert!(o.editing.is_none());
    }

    #[test]
    fn primeiro_uso_so_comeca_com_pasta_valida() {
        let cfg = Config { base_dir: "/nao/existe/devtator".into(), ..Config::default() };
        let mut o = Options::new(&cfg, true, None);
        assert!(o.editing.is_some()); // pasta inválida: já abre editando
        press(&mut o, KeyCode::Esc); // cancela a edição
        assert!(matches!(press(&mut o, KeyCode::Esc), Action::None)); // não começa
        assert!(o.editing.is_some());

        o.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        let tmp = std::env::temp_dir();
        for c in tmp.display().to_string().chars() {
            press(&mut o, KeyCode::Char(c));
        }
        let saved = changed(press(&mut o, KeyCode::Enter));
        assert_eq!(std::path::PathBuf::from(&saved.base_dir), std::fs::canonicalize(&tmp).unwrap());
        assert!(matches!(press(&mut o, KeyCode::Esc), Action::Saved(_))); // agora começa
    }
}
