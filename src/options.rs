//! Opções, dentro do menu. Cada mudança é salva na hora, sem passo de salvar.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::menu::Answer;
use crate::config::{self, Config, HARNESSES};
use crate::diff::{self, Look};
use crate::input::{self, TextInput};
use crate::theme::{self, Theme, pad, truncate};

const WIDTH: u16 = 64;
/// Largura da coluna dos rótulos.
const LABEL: usize = 19;
/// Linhas embaixo da divisória. Fixo, para a caixa ter sempre o mesmo tamanho.
const HELP_ROWS: usize = 3;
const HARNESS_HELP: &str = "Harness que abre na pasta. ←→ troca.";
const PERMISSION_HELP: &str = "Se ele pergunta antes de mudar arquivos e rodar comandos.\nSem pedir, ele faz tudo sozinho. Use só onde você confia.";

enum Item {
    Section(&'static str),
    /// Rótulo e o que a linha edita: chave do Config, ou `permission` e `command`, que são partes do harness.
    Opt(&'static str, &'static str),
}

const ITEMS: [Item; 13] = [
    Item::Section("geral"),
    Item::Opt("pasta base", "base_dir"),
    Item::Opt("harness", "harness"),
    Item::Opt("permissão", "permission"),
    Item::Opt("comando", "command"),
    Item::Section("aparência"),
    Item::Opt("tema", "theme"),
    Item::Opt("fundo", "theme_background"),
    Item::Opt("cantos", "rounded_corners"),
    Item::Section("diff"),
    Item::Opt("modo", "diff_side_by_side"),
    Item::Opt("destaque", "diff_exact"),
    Item::Opt("cores do código", "diff_colors"),
];

/// Opções editadas como texto (Enter edita) em vez de ←→.
fn is_text(key: &str) -> bool {
    matches!(key, "base_dir" | "command")
}

/// Opções que mostram uma amostra do diff embaixo.
fn is_diff(key: &str) -> bool {
    key.starts_with("diff_")
}

/// A ajuda de uma opção.
fn desc(key: &str) -> &'static str {
    match key {
        "harness" => HARNESS_HELP,
        "permission" => PERMISSION_HELP,
        "command" => config::desc("harness"),
        k => config::desc(k),
    }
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

/// Linhas da caixa, na ordem: `Some(i)` é o item `i` de `ITEMS`, None é o espaço antes de uma seção.
fn layout(spaces: bool) -> Vec<Option<usize>> {
    let mut rows = Vec::new();
    for (i, item) in ITEMS.iter().enumerate() {
        if spaces && i > 0 && matches!(item, Item::Section(_)) {
            rows.push(None);
        }
        rows.push(Some(i));
    }
    rows
}

/// A caixa e as linhas que cabem nela. Só depende do tamanho do terminal: bordas, itens, divisória e
/// ajuda. Em terminal baixo, saem os espaços e a lista rola até a opção `row`.
fn frame(area: Rect, row: usize) -> (Rect, Vec<Option<usize>>) {
    let around = 1 + HELP_ROWS + 2;
    let room = (area.height as usize).saturating_sub(1 + around).max(1);
    let mut rows = layout(true);
    if rows.len() > room {
        rows = layout(false);
        let last = rows.iter().position(|i| *i == Some(row)).unwrap_or(0);
        rows.drain(..(last + 1).saturating_sub(room));
        rows.truncate(room);
    }
    let w = WIDTH.min(area.width);
    let h = ((rows.len() + around) as u16).min(area.height.saturating_sub(1));
    (Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }, rows)
}

enum Status {
    Idle,
    Saved,
    Failed(String),
}

pub struct Options {
    pub cfg: Config,
    /// Tema da config em edição: a tela muda de cor na hora.
    theme: Theme,
    row: usize,
    themes: Vec<String>,
    editing: Option<TextInput>,
    pick: usize,
    status: Status,
}

impl Options {
    pub fn new(cfg: &Config) -> Self {
        Self {
            theme: theme::for_config(cfg).0,
            cfg: cfg.clone(),
            row: index_of("theme"),
            themes: theme::names(),
            editing: None,
            pick: 0,
            status: Status::Idle,
        }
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
        match key {
            "base_dir" => config::display(&config::expand_home(&c.base_dir)),
            "harness" => config::preset(&c.harness).map_or("outro", |(i, _)| HARNESSES[i].0).to_string(),
            "permission" => match config::preset(&c.harness) {
                Some((_, false)) => "pede",
                Some((_, true)) => "não pede",
                None => "a do seu comando",
            }
            .to_string(),
            "command" => c.harness.clone(),
            "theme" => c.theme.clone(),
            "theme_background" => if c.theme_background { "do tema" } else { "do terminal" }.to_string(),
            "rounded_corners" => if c.rounded_corners { "arredondados" } else { "retos" }.to_string(),
            "diff_side_by_side" => if c.diff_side_by_side { "lateral" } else { "em sequência" }.to_string(),
            "diff_exact" => if c.diff_exact { "linha e trecho" } else { "só a linha" }.to_string(),
            "diff_colors" => if c.diff_colors { "ligadas" } else { "desligadas" }.to_string(),
            _ => String::new(),
        }
    }

    /// `←` `→` numa opção. Devolve se o valor mudou.
    fn change(&mut self, key: &str, delta: i64) -> bool {
        let c = &mut self.cfg;
        match key {
            "harness" => c.harness = config::next_harness(&c.harness, delta),
            "permission" => match config::switch_permission(&c.harness) {
                Some(cmd) => c.harness = cmd,
                None => return false,
            },
            "theme" => {
                let n = self.themes.len() as i64;
                let i = self.themes.iter().position(|t| *t == c.theme).unwrap_or(0) as i64;
                c.theme = self.themes[(i + delta).rem_euclid(n) as usize].clone();
            }
            "theme_background" => c.theme_background = !c.theme_background,
            "rounded_corners" => c.rounded_corners = !c.rounded_corners,
            "diff_side_by_side" => c.diff_side_by_side = !c.diff_side_by_side,
            "diff_exact" => c.diff_exact = !c.diff_exact,
            "diff_colors" => c.diff_colors = !c.diff_colors,
            _ => return false,
        }
        true
    }

    /// Avisa o loop principal para salvar, e já aplica o tema na tela.
    fn changed(&mut self) -> Answer {
        self.theme = theme::for_config(&self.cfg).0;
        Answer::Changed(self.cfg.clone())
    }

    fn start_edit(&mut self) {
        let text = match key_at(self.row) {
            "base_dir" => self.cfg.base_dir.clone(),
            _ => self.cfg.harness.clone(),
        };
        self.editing = Some(TextInput::new(text));
        self.pick = 0;
    }

    pub fn key(&mut self, key: KeyEvent) -> Answer {
        self.status = Status::Idle;
        if self.editing.is_some() {
            return self.key_edit(key);
        }
        let k = key_at(self.row);
        let delta = match key.code {
            KeyCode::Esc | KeyCode::F(2) => return Answer::Back,
            KeyCode::Up => {
                self.move_row(-1);
                return Answer::None;
            }
            KeyCode::Down => {
                self.move_row(1);
                return Answer::None;
            }
            KeyCode::Enter if is_text(k) => {
                self.start_edit();
                return Answer::None;
            }
            KeyCode::Left => -1,
            KeyCode::Right | KeyCode::Enter => 1,
            _ => return Answer::None,
        };
        if self.change(k, delta) { self.changed() } else { Answer::None }
    }

    /// Clique: no nome seleciona, no valor muda (`‹` volta) ou edita, na sugestão completa.
    /// Fora da caixa volta ao menu.
    pub fn click(&mut self, at: Position, area: Rect) -> Answer {
        self.status = Status::Idle;
        let (rect, rows) = frame(area, self.row);
        if !rect.contains(at) {
            if self.editing.is_none() {
                return Answer::Back;
            }
            self.editing = None;
            return Answer::None;
        }
        let row = (at.y - rect.y).saturating_sub(1) as usize;
        if let Some(ed) = &mut self.editing {
            let pick = row.checked_sub(rows.len() + 1).filter(|_| key_at(self.row) == "base_dir");
            if let Some((name, _)) = pick.and_then(|i| input::suggestions(ed).into_iter().take(HELP_ROWS).nth(i)) {
                input::accept(ed, &name);
                self.pick = 0;
            }
            return Answer::None;
        }
        let item = rows.get(row).copied().flatten().filter(|&i| at.y > rect.y && matches!(ITEMS[i], Item::Opt(..)));
        let Some(item) = item else { return Answer::None };
        self.row = item;
        let value = rect.x + 3 + LABEL as u16;
        match key_at(item) {
            _ if at.x < value => Answer::None,
            k if is_text(k) => {
                self.start_edit();
                Answer::None
            }
            k => {
                let delta = if at.x < value + 2 { -1 } else { 1 };
                if self.change(k, delta) { self.changed() } else { Answer::None }
            }
        }
    }

    fn key_edit(&mut self, key: KeyEvent) -> Answer {
        let base = key_at(self.row) == "base_dir";
        let Some(ed) = self.editing.as_mut() else { return Answer::None };
        let sugg = if base { input::suggestions(ed) } else { Vec::new() };
        let shown = sugg.len().min(HELP_ROWS);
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
                    return Answer::None;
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
        Answer::None
    }

    fn value_spans(&self, key: &str, room: usize) -> Vec<Span<'static>> {
        let t = &self.theme;
        let v = truncate(&self.value(key), room.saturating_sub(4));
        match key {
            "base_dir" => return vec![t.bold(v)],
            "command" => return vec![t.span(t.muted, v)],
            "permission" if config::preset(&self.cfg.harness).is_none() => return vec![t.span(t.muted, v)],
            _ => {}
        }
        let mut out = vec![t.span(t.muted, "‹ "), t.bold(v), t.span(t.muted, " ›")];
        if key == "harness" {
            if !config::is_installed(&self.cfg.harness) {
                out.push(t.span(t.warn, "  não encontrado"));
            }
        }
        out
    }

    /// Enquanto edita a pasta base: se ela existe e quantas pastas tem. Fica no canto da caixa.
    fn path_note(&self) -> Option<Span<'static>> {
        let ed = self.editing.as_ref().filter(|_| key_at(self.row) == "base_dir")?;
        let t = &self.theme;
        Some(match config::resolve_dir(&ed.text).map(|d| config::list_subdirs(&d).len()) {
            Some(1) => t.span(t.ok, "1 pasta"),
            Some(n) => t.span(t.ok, format!("{n} pastas")),
            None => t.span(t.error, "não existe"),
        })
    }

    /// Linhas embaixo da divisória: a ajuda da opção, ou as sugestões enquanto edita.
    fn help(&self, inner_w: usize) -> Vec<Line<'static>> {
        let t = &self.theme;
        let key = key_at(self.row);
        let text = |spans: Vec<Span<'static>>| t.item(false, spans, vec![], inner_w);
        match (&self.editing, key) {
            (Some(ed), "base_dir") => {
                input::suggestion_lines(t, &input::suggestions(ed), self.pick, HELP_ROWS, inner_w)
            }
            (Some(ed), _) => vec![text(match config::is_installed(&ed.text) {
                true => vec![t.span(t.ok, "encontrado no PATH")],
                false => vec![t.span(t.warn, "não encontrado no PATH")],
            })],
            (None, _) => {
                // nas opções do diff, o lugar dos detalhes é da amostra
                let mut lines = desc(key).lines().take(if is_diff(key) { 1 } else { HELP_ROWS });
                let mut out = vec![text(vec![Span::raw(lines.next().unwrap_or("").to_string())])];
                out.extend(lines.map(|l| text(vec![t.span(t.muted, l.to_string())])));
                out
            }
        }
    }

    pub fn draw(&self, f: &mut Frame) {
        let t = &self.theme;
        let area = f.area();
        let (rect, visible) = frame(area, self.row);
        let w = rect.width;
        let inner_w = w.saturating_sub(2) as usize;
        let room = inner_w.saturating_sub(3 + LABEL); // espaço do valor
        let text = |spans: Vec<Span<'static>>| t.item(false, spans, vec![], inner_w);

        // None = divisória ├──┤
        let mut rows: Vec<Option<Line>> = Vec::new();
        let mut edit_row = None;
        for i in visible {
            let Some(i) = i else {
                rows.push(Some(Line::default()));
                continue;
            };
            match &ITEMS[i] {
                Item::Section(name) => rows.push(Some(text(vec![t.span(t.muted, *name)]))),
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
        let mut help = self.help(inner_w);
        help.resize(HELP_ROWS, Line::default());
        rows.extend(help.into_iter().map(Some));

        if rect.height < 3 {
            return;
        }
        let below = Rect { x: rect.x, y: rect.bottom(), width: w, height: 2 };
        t.fill(f, rect);
        t.fill(f, below.intersection(area));
        let mut block = t.panel(t.line).title_top(t.title(vec![t.bold("options")]));
        match &self.status {
            Status::Saved => block = block.title_top(t.title_right(vec![t.span(t.ok, "salvo")])),
            Status::Failed(_) => block = block.title_top(t.title_right(vec![t.span(t.error, "erro")])),
            Status::Idle => {
                if let Some(note) = self.path_note() {
                    block = block.title_top(t.title_right(vec![note]));
                }
            }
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

        if is_diff(key_at(self.row)) && w > 20 && rect.height as usize > HELP_ROWS + 2 {
            let sample = Rect { x: rect.x + 2, y: rect.bottom() - HELP_ROWS as u16, width: w - 4, height: 2 };
            diff::sample(f.buffer_mut(), t, Look::new(&self.cfg), sample);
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
            (None, k) if is_text(k) => &[("↑↓", "escolher"), ("enter", "editar"), ("esc", "voltar")],
            (None, _) => &[("↑↓", "escolher"), ("←→", "mudar"), ("esc", "voltar")],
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

    fn press(o: &mut Options, code: KeyCode) -> Answer {
        o.key(KeyEvent::from(code))
    }

    fn changed(a: Answer) -> Config {
        match a {
            Answer::Changed(c) => c,
            _ => panic!("a mudança não foi enviada para salvar"),
        }
    }

    #[test]
    fn cada_mudanca_e_salva_na_hora() {
        let mut o = Options::new(&Config::default());
        assert_eq!(key_at(o.row), "theme"); // F2 abre no tema
        assert_eq!(changed(press(&mut o, KeyCode::Right)).theme, "devtator-claro");
        press(&mut o, KeyCode::Down); // fundo
        assert!(!changed(press(&mut o, KeyCode::Left)).theme_background);

        press(&mut o, KeyCode::Up); // tema
        press(&mut o, KeyCode::Up); // pula o título "aparência": comando
        assert_eq!(key_at(o.row), "command");
        press(&mut o, KeyCode::Up); // permissão
        assert_eq!(changed(press(&mut o, KeyCode::Right)).harness, HARNESSES[0].2);
        press(&mut o, KeyCode::Up); // harness: a escolha de permissão continua
        assert_eq!(changed(press(&mut o, KeyCode::Right)).harness, HARNESSES[1].2);
        assert!(matches!(press(&mut o, KeyCode::Esc), Answer::Back));
    }

    #[test]
    fn edita_comando_do_harness() {
        let mut o = Options::new(&Config::default());
        o.row = index_of("command");
        press(&mut o, KeyCode::Enter); // abre o campo
        assert!(o.editing.is_some());
        o.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL)); // apaga tudo
        assert!(matches!(press(&mut o, KeyCode::Enter), Answer::None)); // vazio não vale
        for c in "meu-harness --x".chars() {
            press(&mut o, KeyCode::Char(c));
        }
        assert_eq!(changed(press(&mut o, KeyCode::Enter)).harness, "meu-harness --x");
        assert!(o.editing.is_none());
        o.row = index_of("permission"); // num comando seu, quem decide é ele
        assert!(matches!(press(&mut o, KeyCode::Right), Answer::None));
    }

    #[test]
    fn clica_no_valor() {
        let area = Rect::new(0, 0, 90, 30);
        let (rect, rows) = frame(area, 0);
        let y = |key| rect.y + 1 + rows.iter().position(|i| *i == Some(index_of(key))).unwrap() as u16;
        let value = rect.x + 3 + LABEL as u16;
        let mut o = Options::new(&Config { base_dir: "/".into(), ..Config::default() });
        assert!(matches!(o.click(Position::new(rect.x + 4, y("harness")), area), Answer::None));
        assert_eq!(key_at(o.row), "harness"); // no nome: só seleciona
        assert_eq!(changed(o.click(Position::new(value + 5, y("harness")), area)).harness, HARNESSES[1].1);
        assert_eq!(changed(o.click(Position::new(value, y("harness")), area)).harness, HARNESSES[0].1);

        o.click(Position::new(value, y("base_dir")), area);
        let first = input::suggestions(o.editing.as_ref().unwrap())[0].0.clone();
        o.click(Position::new(rect.x + 4, rect.bottom() - 1 - HELP_ROWS as u16), area); // 1ª sugestão
        assert_eq!(o.editing.as_ref().unwrap().text, format!("/{first}/"));
        o.click(Position::new(0, 0), area); // fora: cancela a edição, depois volta
        assert!(o.editing.is_none());
        assert!(matches!(o.click(Position::new(0, 0), area), Answer::Back));
    }

    #[test]
    fn caixa_nao_muda_de_tamanho() {
        use ratatui::{Terminal, backend::TestBackend};
        // linhas onde a caixa começa e termina
        let edges = |o: &Options| {
            let mut term = Terminal::new(TestBackend::new(90, 30)).unwrap();
            term.draw(|f| o.draw(f)).unwrap();
            let buf = term.backend().buffer().clone();
            let find = |c: &str| buf.content.iter().position(|cell| cell.symbol() == c).unwrap() / 90;
            (find("╭"), find("├"), find("╰"))
        };
        let mut o = Options::new(&Config { base_dir: "/".into(), ..Config::default() });
        let size = edges(&o);
        for row in (0..ITEMS.len()).filter(|r| matches!(ITEMS[*r], Item::Opt(..))) {
            o.row = row;
            assert_eq!(edges(&o), size);
            if is_text(key_at(row)) {
                press(&mut o, KeyCode::Enter); // editando, com ou sem sugestões
                assert_eq!(edges(&o), size);
                press(&mut o, KeyCode::Char('?'));
                assert_eq!(edges(&o), size);
                press(&mut o, KeyCode::Esc);
            }
        }
    }

    #[test]
    fn amostra_do_diff_e_terminal_baixo() {
        use ratatui::{Terminal, backend::TestBackend};
        let screen = |o: &Options, h: u16| {
            let mut term = Terminal::new(TestBackend::new(80, h)).unwrap();
            term.draw(|f| o.draw(f)).unwrap();
            let buf = term.backend().buffer().clone();
            (0..h).map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n").collect::<String>()
        };
        let mut o = Options::new(&Config::default());
        o.row = index_of("diff_side_by_side");
        let text = screen(&o, 24);
        assert!(text.contains("‹ em sequência ›") && text.contains("1 -return peso * 1.2") && text.contains("1 +return peso * faixa"));
        assert!(changed(press(&mut o, KeyCode::Right)).diff_side_by_side);
        assert!(screen(&o, 24).contains("1 return peso * 1.2       │   1 return peso * faixa"));

        // terminal baixo: a opção escolhida e a ajuda sempre aparecem, e o clique acerta
        for h in 8..24 {
            for row in (0..ITEMS.len()).filter(|r| matches!(ITEMS[*r], Item::Opt(..))) {
                o.row = row;
                let text = screen(&o, h);
                let Item::Opt(label, key) = ITEMS[row] else { continue };
                let y = text.lines().position(|l| l.contains(&format!("▌ {label}"))).unwrap_or_else(|| panic!("{h} {label}\n{text}"));
                assert!(text.contains(desc(key).lines().next().unwrap()), "{text}");
                o.click(Position::new(12, y as u16), Rect::new(0, 0, 80, h));
                assert_eq!(o.row, row);
            }
        }
    }
}
