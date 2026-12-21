//! Tela de configuração em 3 passos: pasta base, harness e revisar.

use std::path::PathBuf;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::Action;
use crate::config::{self, Config};
use crate::search::fuzzy;
use crate::theme::{self, accent, error, keys, muted, ok, panel, spread, strong};

// Todos sem pedir permissão, no mesmo padrão dos aliases xclaude, xcodex e xkiro.
const OPTIONS: [(&str, &str); 3] = [
    ("Claude Code", "claude --dangerously-skip-permissions"),
    ("Codex", "codex --yolo"),
    ("Kiro", "kiro-cli chat --trust-all-tools"),
];
const OTHER: usize = OPTIONS.len(); // "Outro comando…"
const STEPS: [&str; 3] = ["Pasta base", "Harness", "Revisar"];
const MAX_WIDTH: u16 = 78;
/// Sugestões visíveis abaixo do campo. O espaço fica reservado para a caixa não pular.
const MAX_SUGGESTIONS: usize = 6;

/// Campo de texto com cursor e as teclas de edição do terminal.
#[derive(Default)]
struct TextInput {
    text: String,
    /// Posição do cursor em caracteres, não em bytes.
    cursor: usize,
}

fn is_sep(c: char) -> bool {
    c == '/' || c == ' '
}

impl TextInput {
    fn new(text: String) -> Self {
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn chars(&self) -> Vec<char> {
        self.text.chars().collect()
    }

    fn byte(&self, i: usize) -> usize {
        self.text.char_indices().nth(i).map_or(self.text.len(), |(b, _)| b)
    }

    /// Volta para logo depois da `/` (ou espaço) anterior.
    fn jump_left(&self) -> usize {
        let c = self.chars();
        let mut i = self.cursor;
        if i > 0 && is_sep(c[i - 1]) {
            i -= 1;
        }
        while i > 0 && !is_sep(c[i - 1]) {
            i -= 1;
        }
        i
    }

    /// Avança para logo depois da próxima `/` (ou espaço).
    fn jump_right(&self) -> usize {
        let c = self.chars();
        let mut i = self.cursor;
        while i < c.len() && !is_sep(c[i]) {
            i += 1;
        }
        (i + 1).min(c.len())
    }

    /// Teclas de edição. Devolve true se a tecla foi tratada.
    fn key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let len = self.len();
        match key.code {
            KeyCode::Left if ctrl => self.cursor = self.jump_left(),
            KeyCode::Right if ctrl => self.cursor = self.jump_right(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = len,
            KeyCode::Char('u') if ctrl => {
                let b = self.byte(self.cursor);
                self.text.replace_range(..b, "");
                self.cursor = 0;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let b = self.byte(self.cursor);
                self.text.remove(b);
            }
            KeyCode::Delete if self.cursor < len => {
                let b = self.byte(self.cursor);
                self.text.remove(b);
            }
            KeyCode::Char(c) if !ctrl => {
                let b = self.byte(self.cursor);
                self.text.insert(b, c);
                self.cursor += 1;
            }
            _ => return false,
        }
        true
    }
}

/// Trecho do caminho onde está o cursor: de depois da `/` anterior até a próxima `/`.
fn segment(input: &TextInput) -> (usize, usize) {
    let c = input.chars();
    let cur = input.cursor;
    let start = c[..cur].iter().rposition(|&ch| ch == '/').map_or(0, |i| i + 1);
    let end = c[cur..].iter().position(|&ch| ch == '/').map_or(c.len(), |i| cur + i);
    (start, end)
}

/// Subpastas que completam o que foi digitado antes do cursor, melhores primeiro,
/// com as posições das letras que casaram.
fn suggestions(input: &TextInput) -> Vec<(String, Vec<usize>)> {
    let (start, _) = segment(input);
    if start == 0 {
        return Vec::new(); // ainda não tem `/`
    }
    let c = input.chars();
    let parent: String = c[..start].iter().collect();
    let typed: String = c[start..input.cursor].iter().collect();
    let mut hits: Vec<(usize, String, Vec<usize>)> = config::list_subdirs(&config::expand_home(&parent))
        .into_iter()
        .filter_map(|name| fuzzy(&typed, &name).map(|(score, pos)| (score, name, pos)))
        .collect();
    hits.sort_by_key(|h| h.0); // estável: empate fica em ordem alfabética
    hits.into_iter().map(|(_, name, pos)| (name, pos)).collect()
}

/// Troca o trecho do cursor pela pasta escolhida e põe o cursor depois da `/`.
fn accept(input: &mut TextInput, name: &str) {
    let c = input.chars();
    let (start, end) = segment(input);
    let mut text: String = c[..start].iter().collect();
    text.push_str(name);
    text.push('/');
    let cursor = text.chars().count();
    text.extend(c[end..].iter().skip(1)); // a `/` seguinte já foi posta acima
    *input = TextInput { text, cursor };
}

pub struct Setup {
    step: usize,
    base: TextInput,
    /// Sugestão selecionada abaixo do campo da pasta.
    pick: usize,
    choice: usize,
    custom: TextInput,
    /// Aviso de por que a configuração abriu (ex.: pasta base apagada).
    note: Option<String>,
    error: Option<String>,
}

enum Row<'a> {
    Text(Line<'a>),
    Input(&'a TextInput),
}

impl Setup {
    pub fn new(prev: Option<&Config>, note: Option<String>) -> Self {
        let base = TextInput::new(prev.map_or(config::DEFAULT_BASE.to_string(), |c| c.base_dir.clone()));
        let (choice, custom) = match prev {
            Some(c) => match OPTIONS.iter().position(|(_, cmd)| *cmd == c.harness) {
                Some(i) => (i, TextInput::default()),
                None => (OTHER, TextInput::new(c.harness.clone())),
            },
            None => (0, TextInput::default()),
        };
        Self { step: 0, base, pick: 0, choice, custom, note, error: None }
    }

    pub fn fail(&mut self, msg: String) {
        self.error = Some(msg);
    }

    fn base_dir(&self) -> Option<PathBuf> {
        config::resolve_dir(&self.base.text)
    }

    fn harness(&self) -> String {
        match OPTIONS.get(self.choice) {
            Some((_, cmd)) => cmd.to_string(),
            None => self.custom.text.trim().to_string(),
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        self.error = None;
        match self.step {
            0 => return self.key_base(key),
            1 => self.key_harness(key),
            _ => match key.code {
                KeyCode::Esc => self.step = 1,
                KeyCode::Enter => match self.base_dir() {
                    Some(dir) => {
                        let base_dir = dir.to_string_lossy().into_owned();
                        return Action::Saved(Config { base_dir, harness: self.harness() });
                    }
                    None => self.step = 0, // pasta sumiu entre o passo 1 e o 3
                },
                _ => {}
            },
        }
        Action::None
    }

    fn key_base(&mut self, key: KeyEvent) -> Action {
        let sugg = suggestions(&self.base);
        let shown = sugg.len().min(MAX_SUGGESTIONS);
        match key.code {
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Enter if self.base_dir().is_some() => self.step = 1,
            // Enter com a pasta inválida completa com a sugestão, igual ao Tab
            KeyCode::Enter | KeyCode::Tab => {
                if let Some((name, _)) = sugg.get(self.pick) {
                    accept(&mut self.base, name);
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

    fn stepper(&self) -> Line<'static> {
        let mut spans = vec![Span::raw(" ")];
        for (i, name) in STEPS.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw("   "));
            }
            spans.push(match i.cmp(&self.step) {
                std::cmp::Ordering::Less => ok(format!("✓ {name}")),
                std::cmp::Ordering::Equal => accent(format!("● {name}")),
                std::cmp::Ordering::Greater => muted(format!("○ {name}")),
            });
        }
        Line::from(spans)
    }

    fn installed(cmd: &str) -> Span<'static> {
        match config::is_installed(cmd) {
            true => ok("✓ instalado"),
            false => error("✗ não encontrado"),
        }
    }

    fn rows(&self, width: usize) -> Vec<Row<'_>> {
        let blank = || Row::Text(Line::default());
        let question = |q: &'static str| Row::Text(Line::from(vec![Span::raw(" "), Span::styled(q, strong())]));
        let mut rows = vec![blank(), Row::Text(self.stepper()), blank()];
        match self.step {
            0 => {
                rows.push(question("Onde ficam os seus projetos?"));
                rows.push(Row::Input(&self.base));
                let sugg = suggestions(&self.base);
                let shown = sugg.len().min(MAX_SUGGESTIONS);
                for (i, (name, pos)) in sugg.iter().take(shown).enumerate() {
                    let sel = i == self.pick;
                    let style = if sel { Style::new().fg(theme::STRONG) } else { Style::new() };
                    let mut spans = vec![if sel { accent("▌ ") } else { Span::raw("  ") }];
                    spans.extend(theme::highlighted(name, pos, style));
                    spans.push(muted("/"));
                    let mut line = spread(spans, vec![], width);
                    if sel {
                        line = line.style(Style::new().bg(theme::SELECTED_BG));
                    }
                    rows.push(Row::Text(line));
                }
                for _ in shown..MAX_SUGGESTIONS {
                    rows.push(blank());
                }
                rows.push(Row::Text(match sugg.len() > shown {
                    true => Line::from(muted(format!("  … mais {}", sugg.len() - shown))),
                    false => Line::default(),
                }));
                rows.push(Row::Text(match (self.base_dir(), sugg.get(self.pick)) {
                    (Some(d), _) => {
                        let n = config::list_subdirs(&d).len();
                        let s = if n == 1 { "subpasta" } else { "subpastas" };
                        Line::from(vec![Span::raw(" "), ok(format!("✓ pasta encontrada · {n} {s}"))])
                    }
                    (None, Some((name, _))) => Line::from(vec![
                        Span::raw(" "),
                        error("✗ pasta não existe · "),
                        accent("↵"),
                        muted(format!(" completa com {name}/")),
                    ]),
                    (None, None) => Line::from(vec![Span::raw(" "), error("✗ pasta não existe")]),
                }));
                if let Some(note) = &self.note {
                    rows.push(Row::Text(Line::from(vec![Span::raw(" "), muted(note.clone())])));
                }
            }
            1 => {
                rows.push(question("Qual harness abrir nos projetos?"));
                rows.push(blank());
                let names = OPTIONS.iter().map(|(name, _)| *name).chain(["Outro comando…"]);
                for (i, name) in names.enumerate() {
                    let sel = i == self.choice;
                    let marker = if sel { accent("▌ ") } else { Span::raw("  ") };
                    let label = if sel { Span::styled(name, strong()) } else { Span::raw(name) };
                    let status = match OPTIONS.get(i) {
                        Some((_, cmd)) => vec![Self::installed(cmd)],
                        None if !self.custom.text.trim().is_empty() => vec![Self::installed(&self.custom.text)],
                        None => vec![],
                    };
                    let mut line = spread(vec![marker, label], status, width);
                    if sel {
                        line = line.style(Style::new().bg(theme::SELECTED_BG));
                    }
                    rows.push(Row::Text(line));
                }
                if self.choice == OTHER {
                    rows.push(Row::Input(&self.custom));
                }
                rows.push(blank());
                let cmd = self.harness();
                rows.push(Row::Text(match cmd.is_empty() {
                    true => Line::from(muted(" digite o comando que abre o harness")),
                    false => Line::from(vec![muted(" comando: "), Span::raw(cmd)]),
                }));
            }
            _ => {
                let base = self.base_dir().map(|d| d.display().to_string()).unwrap_or_default();
                let n = self.base_dir().map_or(0, |d| config::list_subdirs(&d).len());
                let label = |l: &'static str| muted(format!(" {l:<13}"));
                rows.push(Row::Text(spread(
                    vec![label("Pasta base"), Span::raw(base)],
                    vec![muted(format!("{n} subpastas"))],
                    width,
                )));
                rows.push(Row::Text(Line::from(vec![label("Harness"), Span::raw(self.harness())])));
                rows.push(Row::Text(spread(
                    vec![label("Arquivo"), Span::raw(config::display(&config::path()))],
                    vec![muted("pode editar à mão")],
                    width,
                )));
            }
        }
        if let Some(e) = &self.error {
            rows.push(blank());
            rows.push(Row::Text(Line::from(vec![Span::raw(" "), error(e.clone())])));
        }
        rows.push(blank());
        rows
    }

    pub fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let width = area.width.min(MAX_WIDTH);
        let rows = self.rows(width.saturating_sub(4) as usize);
        let height: u16 = rows.iter().map(|r| if let Row::Input(_) = r { 3 } else { 1 }).sum::<u16>() + 2;

        let [col] = Layout::horizontal([Constraint::Length(width)]).flex(Flex::Center).areas(area);
        let [rect] = Layout::vertical([Constraint::Length(height)]).flex(Flex::Center).areas(col);

        let footer = match self.step {
            0 => keys(&[("↵", "próximo"), ("tab", "completar"), ("↑↓", "sugestão"), ("ctrl+←→", "pular /"), ("esc", "sair")]),
            1 if self.choice == OTHER => keys(&[("↵", "escolher"), ("↑↓", "mover"), ("ctrl+←→", "pular"), ("esc", "voltar")]),
            1 => keys(&[("↵", "escolher"), ("↑↓", "mover"), ("esc", "voltar")]),
            _ => keys(&[("↵", "salvar e abrir"), ("esc", "voltar")]),
        };
        let block = panel("devtator · configuração", false)
            .title_top(Line::from(muted(format!("{} de {}", self.step + 1, STEPS.len()))).right_aligned())
            .title_bottom(footer);
        let inner = block.inner(rect);
        f.render_widget(block, rect);

        let mut y = inner.y;
        for row in rows {
            let h = if let Row::Input(_) = row { 3 } else { 1 };
            if y + h > inner.bottom() {
                break;
            }
            let r = Rect { x: inner.x, y, width: inner.width, height: h };
            match row {
                Row::Text(line) => f.render_widget(Paragraph::new(line), r),
                Row::Input(input) => draw_input(f, r, input),
            }
            y += h;
        }
    }
}

/// Campo com borda em destaque e o cursor real do terminal.
/// Texto maior que o campo rola para o cursor ficar sempre visível.
fn draw_input(f: &mut Frame, area: Rect, input: &TextInput) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme::ACCENT));
    let inner = block.inner(area);
    let room = inner.width.saturating_sub(2) as usize; // 1 de margem + 1 para o cursor no fim
    let offset = input.cursor.saturating_sub(room);
    let visible: String = input.text.chars().skip(offset).take(room).collect();
    f.render_widget(Paragraph::new(Line::from(vec![Span::raw(" "), Span::raw(visible)])).block(block), area);
    f.set_cursor_position((inner.x + 1 + (input.cursor - offset) as u16, inner.y));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn press(input: &mut TextInput, code: KeyCode, ctrl: bool) {
        let mods = if ctrl { KeyModifiers::CONTROL } else { KeyModifiers::NONE };
        input.key(KeyEvent::new(code, mods));
    }

    #[test]
    fn edita_e_pula_entre_barras() {
        let mut t = TextInput::new("/var/www/conf".into());
        press(&mut t, KeyCode::Left, true);
        assert_eq!(t.cursor, 9); // /var/www/|conf
        press(&mut t, KeyCode::Left, true);
        assert_eq!(t.cursor, 5); // /var/|www/conf
        press(&mut t, KeyCode::Right, true);
        assert_eq!(t.cursor, 9);
        press(&mut t, KeyCode::Left, false);
        press(&mut t, KeyCode::Char('x'), false);
        assert_eq!(t.text, "/var/wwwx/conf"); // digita no meio
        press(&mut t, KeyCode::Backspace, false);
        press(&mut t, KeyCode::Char('a'), true);
        assert_eq!((t.text.as_str(), t.cursor), ("/var/www/conf", 0));
        press(&mut t, KeyCode::Left, true);
        assert_eq!(t.cursor, 0); // não passa do começo
    }

    #[test]
    fn sugere_e_completa_pasta() {
        let tmp = std::env::temp_dir().join(format!("devtator-sug-{}", std::process::id()));
        for d in ["alpha", "beta", "albatroz/x", ".oculta"] {
            fs::create_dir_all(tmp.join(d)).unwrap();
        }
        let t = tmp.display().to_string();

        let mut input = TextInput::new(format!("{t}/al"));
        let names: Vec<String> = suggestions(&input).into_iter().map(|s| s.0).collect();
        assert_eq!(names, ["albatroz", "alpha"]); // ocultas ficam de fora
        accept(&mut input, "alpha");
        assert_eq!(input.text, format!("{t}/alpha/"));
        assert_eq!(input.cursor, input.len());

        // cursor no meio: troca só o trecho dele e mantém o resto
        let mut input = TextInput::new(format!("{t}/b/resto"));
        input.cursor = format!("{t}/b").chars().count();
        accept(&mut input, "beta");
        assert_eq!(input.text, format!("{t}/beta/resto"));
        assert_eq!(input.cursor, format!("{t}/beta/").chars().count());

        assert!(suggestions(&TextInput::new("sem-barra".into())).is_empty());
        fs::remove_dir_all(&tmp).unwrap();
    }
}
