//! Identidade visual: o tema carregado de arquivo e as peças visuais no estilo btop.
//! Nenhuma tela usa cor fixa: toda cor sai daqui.

use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding};

use crate::config;

/// Temas que vêm com o devtator. O primeiro é o padrão e a reserva das cores que faltarem.
const BUILTIN: [(&str, &str); 2] = [
    ("devtator", include_str!("../themes/devtator.toml")),
    ("devtator-claro", include_str!("../themes/devtator-claro.toml")),
];
pub const DEFAULT: &str = BUILTIN[0].0;
/// Onde o `.deb` instala os temas, para você copiar e editar.
pub const SYSTEM_DIR: &str = "/usr/share/devtator/themes";
/// Números dos títulos das caixas, como no btop.
pub const SUP: [&str; 9] = ["¹", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸", "⁹"];

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub title: Color,
    pub accent: Color,
    pub muted: Color,
    pub inactive: Color,
    pub selected_bg: Color,
    pub selected_fg: Color,
    pub box_search: Color,
    pub box_list: Color,
    pub box_preview: Color,
    pub box_config: Color,
    pub ok: Color,
    pub warn: Color,
    pub error: Color,
    /// Vem da opção `rounded_corners`, não do arquivo do tema.
    pub rounded: bool,
}

impl Theme {
    fn blank() -> Self {
        let c = Color::Reset;
        Self {
            bg: c, fg: c, title: c, accent: c, muted: c, inactive: c, selected_bg: c, selected_fg: c,
            box_search: c, box_list: c, box_preview: c, box_config: c, ok: c, warn: c, error: c,
            rounded: true,
        }
    }

    /// Nome no arquivo de cada cor.
    fn slots(&mut self) -> [(&'static str, &mut Color); 15] {
        [
            ("bg", &mut self.bg),
            ("fg", &mut self.fg),
            ("title", &mut self.title),
            ("accent", &mut self.accent),
            ("muted", &mut self.muted),
            ("inactive", &mut self.inactive),
            ("selected_bg", &mut self.selected_bg),
            ("selected_fg", &mut self.selected_fg),
            ("box_search", &mut self.box_search),
            ("box_list", &mut self.box_list),
            ("box_preview", &mut self.box_preview),
            ("box_config", &mut self.box_config),
            ("ok", &mut self.ok),
            ("warn", &mut self.warn),
            ("error", &mut self.error),
        ]
    }

    // ---- peças visuais ----

    pub fn base(&self) -> Style {
        Style::new().fg(self.fg).bg(self.bg)
    }

    /// Limpa a área e pinta com o fundo e o texto do tema.
    pub fn fill(&self, f: &mut Frame, area: Rect) {
        f.render_widget(Clear, area);
        f.render_widget(Block::new().style(self.base()), area);
    }

    pub fn span<'a>(&self, color: Color, s: impl Into<Cow<'a, str>>) -> Span<'a> {
        Span::styled(s, Style::new().fg(color))
    }

    pub fn strong(&self) -> Style {
        Style::new().fg(self.title).add_modifier(Modifier::BOLD)
    }

    /// Caixa com a borda na cor do papel dela.
    pub fn panel<'a>(&self, border: Color) -> Block<'a> {
        Block::bordered()
            .border_type(if self.rounded { BorderType::Rounded } else { BorderType::Plain })
            .border_style(Style::new().fg(border))
            .padding(Padding::horizontal(1))
    }

    /// Título da caixa: número em destaque e nome.
    pub fn heading(&self, num: &'static str, name: &'static str) -> Vec<Span<'static>> {
        vec![self.span(self.accent, num), Span::styled(name, self.strong())]
    }

    /// Linha de borda com pedaços `┐…┌`, a marca do btop. `right` encosta à direita.
    pub fn edge<'a>(&self, border: Color, tags: Vec<Vec<Span<'a>>>, right: bool) -> Line<'a> {
        let b = Style::new().fg(border);
        let mut spans = Vec::new();
        if !right {
            spans.push(Span::styled("─", b));
        }
        for tag in tags {
            spans.push(Span::styled("┐", b));
            spans.extend(tag);
            spans.push(Span::styled("┌", b));
        }
        if right {
            spans.push(Span::styled("─", b));
            return Line::from(spans).right_aligned();
        }
        Line::from(spans)
    }

    /// Atalhos como botões na borda: `─┐↵ abrir┌┐esc sair┌`.
    pub fn buttons(&self, border: Color, pairs: &[(&str, &str)]) -> Line<'static> {
        let tags = pairs
            .iter()
            .map(|(key, desc)| {
                vec![self.span(self.accent, key.to_string()), Span::raw(" "), self.span(self.muted, desc.to_string())]
            })
            .collect();
        self.edge(border, tags, false)
    }

    /// Nome com as letras que casaram com a busca em destaque.
    pub fn highlighted(&self, name: &str, positions: &[usize], base: Style) -> Vec<Span<'static>> {
        let hit = Style::new().fg(self.accent).add_modifier(Modifier::BOLD);
        name.chars()
            .enumerate()
            .map(|(k, c)| Span::styled(c.to_string(), if positions.contains(&k) { hit } else { base }))
            .collect()
    }
}

/// Linha com `left` à esquerda e `right` encostado à direita em `width` colunas.
/// Se não couber, mostra só a esquerda.
pub fn spread<'a>(left: Vec<Span<'a>>, right: Vec<Span<'a>>, width: usize) -> Line<'a> {
    let lw: usize = left.iter().map(Span::width).sum();
    let rw: usize = right.iter().map(Span::width).sum();
    let mut spans = left;
    if lw + rw < width {
        spans.push(Span::raw(" ".repeat(width - lw - rw)));
        spans.extend(right);
    } else if lw < width {
        spans.push(Span::raw(" ".repeat(width - lw)));
    }
    Line::from(spans)
}

/// Corta o texto em `max` caracteres, com `…` no fim.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

// ---- leitura dos temas ----

/// `"#rrggbb"` ou `"default"` (cor do terminal).
fn parse_color(s: &str) -> Option<Color> {
    if s == "default" {
        return Some(Color::Reset);
    }
    let hex = s.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// Aplica as cores do arquivo sobre `base`. Cor faltando fica a de `base`.
/// Cor inválida também fica a de `base`, e vira um aviso.
fn parse(name: &str, text: &str, base: &Theme, warnings: &mut Vec<String>) -> Theme {
    let mut theme = base.clone();
    let table: toml::Table = match text.parse() {
        Ok(t) => t,
        Err(e) => {
            warnings.push(format!("tema {name}: arquivo inválido ({})", e.message()));
            return theme;
        }
    };
    for (key, slot) in theme.slots() {
        if let Some(value) = table.get(key) {
            match value.as_str().and_then(parse_color) {
                Some(color) => *slot = color,
                None => warnings.push(format!("tema {name}: cor inválida em {key}, usando a padrão")),
            }
        }
    }
    theme
}

fn builtin_base() -> Theme {
    parse(DEFAULT, BUILTIN[0].1, &Theme::blank(), &mut Vec::new())
}

/// Pastas de temas, na ordem de prioridade: os seus primeiro.
fn dirs() -> [PathBuf; 2] {
    [config::dir().join("themes"), PathBuf::from(SYSTEM_DIR)]
}

/// Texto do tema: arquivo da primeira pasta que tiver, senão o embutido.
fn find_in(dirs: &[PathBuf], name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') {
        return None; // é um nome, não um caminho
    }
    dirs.iter()
        .find_map(|d| fs::read_to_string(d.join(format!("{name}.toml"))).ok())
        .or_else(|| BUILTIN.iter().find(|(n, _)| *n == name).map(|(_, t)| t.to_string()))
}

/// Carrega o tema pelo nome. Nunca falha: o que der errado vira aviso e usa o `devtator`.
pub fn load(name: &str) -> (Theme, Vec<String>) {
    let base = builtin_base();
    let mut warnings = Vec::new();
    let theme = match find_in(&dirs(), name) {
        Some(text) => parse(name, &text, &base, &mut warnings),
        None => {
            warnings.push(format!("tema {name} não encontrado, usando {DEFAULT}"));
            base
        }
    };
    (theme, warnings)
}

/// Nomes de todos os temas disponíveis, em ordem alfabética.
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = BUILTIN.iter().map(|(n, _)| n.to_string()).collect();
    for dir in dirs() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension() == Some("toml".as_ref()) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    names.push(stem.to_string());
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Pasta dos temas do usuário, para mostrar na tela.
pub fn user_dir() -> PathBuf {
    config::dir().join("themes")
}

/// Tema já ajustado pelas opções visuais do config.
pub fn for_config(cfg: &config::Config) -> (Theme, Vec<String>) {
    let (mut theme, warnings) = load(&cfg.theme);
    theme.rounded = cfg.rounded_corners;
    if !cfg.theme_background {
        theme.bg = Color::Reset; // usa o fundo do terminal
    }
    (theme, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temas_embutidos_sem_aviso() {
        for (name, text) in BUILTIN {
            let mut warnings = Vec::new();
            let theme = parse(name, text, &Theme::blank(), &mut warnings);
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
            assert_ne!(theme.accent, Color::Reset, "{name} sem accent");
        }
    }

    #[test]
    fn le_cores() {
        assert_eq!(parse_color("#5fd7ff"), Some(Color::Rgb(0x5f, 0xd7, 0xff)));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("azul"), None);
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#gggggg"), None);

        let base = builtin_base();
        let mut warnings = Vec::new();
        let theme = parse("meu", "accent = \"#ff0000\"\nfg = \"azul\"\n", &base, &mut warnings);
        assert_eq!(theme.accent, Color::Rgb(0xff, 0, 0)); // cor do arquivo
        assert_eq!(theme.bg, base.bg); // faltando: usa a do devtator
        assert_eq!(theme.fg, base.fg); // inválida: usa a do devtator
        assert_eq!(warnings.len(), 1);

        let mut warnings = Vec::new();
        assert_eq!(parse("ruim", "isso não é toml", &base, &mut warnings), base);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn tema_do_usuario_tem_prioridade() {
        let tmp = std::env::temp_dir().join(format!("devtator-theme-{}", std::process::id()));
        let (user, system) = (tmp.join("user"), tmp.join("system"));
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&system).unwrap();
        fs::write(user.join("devtator.toml"), "accent = \"#010203\"").unwrap();
        fs::write(system.join("devtator.toml"), "accent = \"#ffffff\"").unwrap();
        let dirs = [user.clone(), system.clone()];

        assert_eq!(find_in(&dirs, "devtator").unwrap(), "accent = \"#010203\"");
        assert!(find_in(&dirs, "devtator-claro").unwrap().contains("#0969da")); // embutido
        assert_eq!(find_in(&dirs, "nao-existe"), None);
        assert_eq!(find_in(&dirs, "../user/devtator"), None); // só nome, nunca caminho
        fs::remove_dir_all(&tmp).unwrap();
    }
}
