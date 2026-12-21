//! Campo de texto com cursor e as sugestões de pasta. Usado no assistente e no menu de opções.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::config;
use crate::search::fuzzy;
use crate::theme::{Theme, spread};

/// Campo de texto com cursor e as teclas de edição do terminal.
#[derive(Default, Clone)]
pub struct TextInput {
    pub text: String,
    /// Posição do cursor em caracteres, não em bytes.
    pub cursor: usize,
}

fn is_sep(c: char) -> bool {
    c == '/' || c == ' '
}

impl TextInput {
    pub fn new(text: String) -> Self {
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
    pub fn key(&mut self, key: KeyEvent) -> bool {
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
pub fn suggestions(input: &TextInput, hidden: bool) -> Vec<(String, Vec<usize>)> {
    let (start, _) = segment(input);
    if start == 0 {
        return Vec::new(); // ainda não tem `/`
    }
    let c = input.chars();
    let parent: String = c[..start].iter().collect();
    let typed: String = c[start..input.cursor].iter().collect();
    let mut hits: Vec<(usize, String, Vec<usize>)> =
        config::list_subdirs(&config::expand_home(&parent), hidden)
            .into_iter()
            .filter_map(|name| fuzzy(&typed, &name).map(|(score, pos)| (score, name, pos)))
            .collect();
    hits.sort_by_key(|h| h.0); // estável: empate fica em ordem alfabética
    hits.into_iter().map(|(_, name, pos)| (name, pos)).collect()
}

/// Troca o trecho do cursor pela pasta escolhida e põe o cursor depois da `/`.
pub fn accept(input: &mut TextInput, name: &str) {
    let c = input.chars();
    let (start, end) = segment(input);
    let mut text: String = c[..start].iter().collect();
    text.push_str(name);
    text.push('/');
    let cursor = text.chars().count();
    text.extend(c[end..].iter().skip(1)); // a `/` seguinte já foi posta acima
    *input = TextInput { text, cursor };
}

/// Campo com borda em destaque e o cursor real do terminal.
/// Texto maior que o campo rola para o cursor ficar sempre visível.
pub fn draw(f: &mut Frame, area: Rect, input: &TextInput, t: &Theme) {
    let block = t.panel(t.accent);
    let inner = block.inner(area);
    let room = inner.width.saturating_sub(1) as usize; // 1 para o cursor no fim
    let offset = input.cursor.saturating_sub(room);
    let visible: String = input.text.chars().skip(offset).take(room).collect();
    f.render_widget(Paragraph::new(visible).block(block), area);
    f.set_cursor_position((inner.x + (input.cursor - offset) as u16, inner.y));
}

/// Linhas das sugestões: sempre `max` linhas + uma de "… mais N", para a caixa não pular.
pub fn suggestion_lines(
    t: &Theme,
    sugg: &[(String, Vec<usize>)],
    pick: usize,
    max: usize,
    width: usize,
) -> Vec<Line<'static>> {
    let shown = sugg.len().min(max);
    let mut lines: Vec<Line> = Vec::new();
    for (i, (name, pos)) in sugg.iter().take(shown).enumerate() {
        let sel = i == pick;
        let style = if sel { Style::new().fg(t.selected_fg) } else { Style::new() };
        let mut spans = vec![if sel { t.span(t.accent, "▌ ") } else { Span::raw("  ") }];
        spans.extend(t.highlighted(name, pos, style));
        spans.push(t.span(t.muted, "/"));
        let mut line = spread(spans, vec![], width);
        if sel {
            line = line.style(Style::new().bg(t.selected_bg));
        }
        lines.push(line);
    }
    lines.resize(max, Line::default());
    lines.push(match sugg.len() > shown {
        true => Line::from(t.span(t.muted, format!("  … mais {}", sugg.len() - shown))),
        false => Line::default(),
    });
    lines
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
        let names: Vec<String> = suggestions(&input, false).into_iter().map(|s| s.0).collect();
        assert_eq!(names, ["albatroz", "alpha"]); // ocultas ficam de fora
        let all: Vec<String> = suggestions(&TextInput::new(format!("{t}/")), true).into_iter().map(|s| s.0).collect();
        assert!(all.contains(&".oculta".to_string())); // com show_hidden aparecem
        accept(&mut input, "alpha");
        assert_eq!(input.text, format!("{t}/alpha/"));
        assert_eq!(input.cursor, input.len());

        // cursor no meio: troca só o trecho dele e mantém o resto
        let mut input = TextInput::new(format!("{t}/b/resto"));
        input.cursor = format!("{t}/b").chars().count();
        accept(&mut input, "beta");
        assert_eq!(input.text, format!("{t}/beta/resto"));
        assert_eq!(input.cursor, format!("{t}/beta/").chars().count());

        assert!(suggestions(&TextInput::new("sem-barra".into()), false).is_empty());
        fs::remove_dir_all(&tmp).unwrap();
    }
}
