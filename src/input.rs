//! Campo de texto com cursor e as sugestões de pasta. Usado nas opções e na primeira vez.

use std::path::is_separator;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Line;

use crate::config;
use crate::search::fuzzy;
use crate::sys;
use crate::theme::Theme;

/// Campo de texto com cursor e as teclas de edição do terminal.
#[derive(Default, Clone)]
pub struct TextInput {
    pub text: String,
    /// Posição do cursor em caracteres, não em bytes.
    pub cursor: usize,
}

/// Ctrl+Backspace, que muitos terminais mandam como Ctrl+H. O Alt e o Ctrl+W fazem o mesmo no shell.
pub fn erases_word(key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Backspace => ctrl || key.modifiers.contains(KeyModifiers::ALT),
        KeyCode::Char('h' | 'w') => ctrl,
        _ => false,
    }
}

fn is_sep(c: char) -> bool {
    is_separator(c) || c == ' '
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
        let ctrl = holds_ctrl(key);
        let len = self.len();
        match key.code {
            _ if erases_word(key) => {
                let start = self.jump_left();
                let range = self.byte(start)..self.byte(self.cursor);
                self.text.replace_range(range, "");
                self.cursor = start;
            }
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

/// O Ctrl está apertado? O AltGr não conta: ele escreve letras.
pub fn holds_ctrl(key: KeyEvent) -> bool {
    let altgr = sys::ALTGR_IS_CTRL_ALT && key.modifiers.contains(KeyModifiers::ALT);
    key.modifiers.contains(KeyModifiers::CONTROL) && !altgr
}

/// Trecho do caminho onde está o cursor: de depois da `/` anterior até a próxima `/`.
fn segment(input: &TextInput) -> (usize, usize) {
    let c = input.chars();
    let cur = input.cursor;
    let start = c[..cur].iter().rposition(|&ch| is_separator(ch)).map_or(0, |i| i + 1);
    let end = c[cur..].iter().position(|&ch| is_separator(ch)).map_or(c.len(), |i| cur + i);
    (start, end)
}

/// Subpastas que completam o que foi digitado antes do cursor, melhores primeiro,
/// com as posições das letras que casaram.
pub fn suggestions(input: &TextInput) -> Vec<(String, Vec<usize>)> {
    let (start, _) = segment(input);
    if start == 0 {
        return Vec::new(); // ainda não tem `/`
    }
    let c = input.chars();
    let parent: String = c[..start].iter().collect();
    let typed: String = c[start..input.cursor].iter().collect();
    let mut hits: Vec<(usize, String, Vec<usize>)> =
        config::list_subdirs(&config::expand_home(&parent))
            .into_iter()
            .filter_map(|name| fuzzy(&typed, &name).map(|(score, pos)| (score, name, pos)))
            .collect();
    hits.sort_by_key(|h| h.0); // estável: empate fica em ordem alfabética
    hits.into_iter().map(|(_, name, pos)| (name, pos)).collect()
}

/// O que falta para completar a pasta digitada: (nome, resto). Só com o cursor no fim.
pub fn completion(input: &TextInput) -> Option<(String, String)> {
    let (start, end) = segment(input);
    let typed: String = input.chars()[start..end].iter().collect();
    if typed.is_empty() || input.cursor != input.len() {
        return None;
    }
    let (name, _) = suggestions(input).into_iter().find(|(n, _)| config::begins(n, &typed) && *n != typed)?;
    let rest = name[typed.len()..].to_string();
    Some((name, rest))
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

/// As primeiras `max` sugestões, uma por linha. `inner_w` é a largura dentro das bordas da caixa.
pub fn suggestion_lines(
    t: &Theme,
    sugg: &[(String, Vec<usize>)],
    pick: usize,
    max: usize,
    inner_w: usize,
) -> Vec<Line<'static>> {
    let line = |(i, (name, pos)): (usize, &(String, Vec<usize>))| {
        let sel = i == pick;
        let mut spans = t.highlighted(name, pos, t.name_style(sel));
        spans.push(t.span(t.muted, "/"));
        t.item(sel, spans, vec![], inner_w)
    };
    sugg.iter().take(max).enumerate().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn press(input: &mut TextInput, code: KeyCode, ctrl: bool) {
        let mods = if ctrl { KeyModifiers::CONTROL } else { KeyModifiers::NONE };
        input.key(KeyEvent::new(code, mods));
    }

    /// No ABNT2 sem a tecla da `/`, ela é AltGr+Q.
    #[cfg(windows)]
    #[test]
    fn altgr_escreve() {
        let mut t = TextInput::new("C:".into());
        t.key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::CONTROL | KeyModifiers::ALT));
        assert_eq!(t.text, "C:/");
        press(&mut t, KeyCode::Char('q'), true);
        assert_eq!(t.text, "C:/");
    }

    #[cfg(windows)]
    #[test]
    fn completa_com_qualquer_maiuscula() {
        let root = std::env::var("SystemRoot").unwrap().to_lowercase();
        let done = completion(&TextInput::new(format!("{root}/SYSTEM3")));
        assert_eq!(done.map(|(name, rest)| (name.to_lowercase(), rest)), Some(("system32".into(), "2".into())));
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
        // apagar a palavra tira o mesmo que a seta pula
        press(&mut t, KeyCode::Backspace, true);
        press(&mut t, KeyCode::Char('e'), true);
        press(&mut t, KeyCode::Backspace, true);
        assert_eq!(t.text, "/var/www/");
        press(&mut t, KeyCode::Char('h'), true); // como o Terminator manda
        assert_eq!((t.text.as_str(), t.cursor), ("/var/", 5));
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
        assert_eq!(names, ["albatroz", "alpha"]);
        let all: Vec<String> = suggestions(&TextInput::new(format!("{t}/"))).into_iter().map(|s| s.0).collect();
        assert!(all.contains(&".oculta".to_string()));
        accept(&mut input, "alpha");
        assert_eq!(input.text, format!("{t}/alpha/"));
        assert_eq!(input.cursor, input.len());

        let done = completion(&TextInput::new(format!("{t}/alb")));
        assert_eq!(done, Some(("albatroz".into(), "atroz".into())));
        assert_eq!(completion(&TextInput::new(format!("{t}/"))), None); // nada digitado ainda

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
