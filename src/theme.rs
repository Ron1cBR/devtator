//! Identidade visual: o tema carregado de arquivo e as peças visuais.
//! Nenhuma tela usa cor fixa: toda cor sai daqui.

use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};

use crate::config;

/// Temas que vêm com o devtator. O primeiro é o padrão e a reserva das cores que faltarem.
const BUILTIN: [(&str, &str); 6] = [
    ("devtator", include_str!("../themes/devtator.toml")),
    ("devtator-claro", include_str!("../themes/devtator-claro.toml")),
    ("brasa", include_str!("../themes/brasa.toml")),
    ("floresta", include_str!("../themes/floresta.toml")),
    ("papel", include_str!("../themes/papel.toml")),
    ("meia-noite", include_str!("../themes/meia-noite.toml")),
];
pub const DEFAULT: &str = BUILTIN[0].0;
/// Onde o `.deb` instala os temas, para você copiar e editar.
pub const SYSTEM_DIR: &str = "/usr/share/devtator/themes";

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub select: Color,
    pub ok: Color,
    pub warn: Color,
    pub error: Color,
    /// Vem da opção `rounded_corners`, não do arquivo do tema.
    pub rounded: bool,
}

impl Theme {
    fn blank() -> Self {
        let c = Color::Reset;
        Self { bg: c, fg: c, muted: c, line: c, accent: c, select: c, ok: c, warn: c, error: c, rounded: true }
    }

    /// Nome no arquivo de cada cor.
    fn slots(&mut self) -> [(&'static str, &mut Color); 9] {
        [
            ("bg", &mut self.bg),
            ("fg", &mut self.fg),
            ("muted", &mut self.muted),
            ("line", &mut self.line),
            ("accent", &mut self.accent),
            ("select", &mut self.select),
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

    /// Texto em destaque: a cor do texto, em negrito.
    pub fn bold<'a>(&self, s: impl Into<Cow<'a, str>>) -> Span<'a> {
        Span::styled(s, Style::new().fg(self.fg).add_modifier(Modifier::BOLD))
    }

    /// Caixa com a borda nesta cor.
    pub fn panel<'a>(&self, border: Color) -> Block<'a> {
        Block::bordered()
            .border_type(if self.rounded { BorderType::Rounded } else { BorderType::Plain })
            .border_style(Style::new().fg(border))
    }

    /// Título na borda de cima: `─ texto ` à esquerda.
    pub fn title<'a>(&self, spans: Vec<Span<'a>>) -> Line<'a> {
        let mut out = vec![self.span(self.line, "─ ")];
        out.extend(spans);
        out.push(Span::raw(" "));
        Line::from(out)
    }

    /// Título na borda de cima, encostado à direita: ` texto ─`.
    pub fn title_right<'a>(&self, spans: Vec<Span<'a>>) -> Line<'a> {
        let mut out = vec![Span::raw(" ")];
        out.extend(spans);
        out.push(self.span(self.line, " ─"));
        Line::from(out).right_aligned()
    }

    /// Linha de teclas embaixo da caixa: tecla no texto normal, descrição apagada.
    pub fn keys(&self, pairs: &[(&str, &str)]) -> Line<'static> {
        let mut spans = Vec::new();
        for (i, (key, desc)) in pairs.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw("  "));
            }
            spans.push(self.span(self.fg, key.to_string()));
            spans.push(self.span(self.muted, format!(" {desc}")));
        }
        Line::from(spans)
    }

    /// Nome com as letras que casaram com a busca em destaque.
    pub fn highlighted(&self, name: &str, positions: &[usize], base: Style) -> Vec<Span<'static>> {
        let hit = Style::new().fg(self.accent).add_modifier(Modifier::BOLD);
        name.chars()
            .enumerate()
            .map(|(k, c)| Span::styled(c.to_string(), if positions.contains(&k) { hit } else { base }))
            .collect()
    }

    /// Linha de uma caixa: marca `▌` da seleção, conteúdo e uma coluna de folga, como na proposta.
    /// `inner_w` é a largura dentro das bordas.
    pub fn item<'a>(&self, sel: bool, left: Vec<Span<'a>>, right: Vec<Span<'a>>, inner_w: usize) -> Line<'a> {
        let marker = if sel { self.span(self.accent, "▌") } else { Span::raw(" ") };
        let mut spans = vec![marker];
        spans.extend(spread(left, right, inner_w.saturating_sub(2)).spans);
        spans.push(Span::raw(" "));
        let line = Line::from(spans);
        if sel { line.style(Style::new().bg(self.select)) } else { line }
    }

    /// Estilo do nome na linha selecionada (negrito) ou não.
    pub fn name_style(&self, sel: bool) -> Style {
        match sel {
            true => Style::new().fg(self.fg).add_modifier(Modifier::BOLD),
            false => Style::new().fg(self.fg),
        }
    }

    /// Divisória `├───┤` sobre a borda da caixa, na linha `y`.
    pub fn divider(&self, f: &mut Frame, rect: Rect, y: u16) {
        let w = rect.width as usize;
        if w < 2 {
            return;
        }
        let line = format!("├{}┤", "─".repeat(w - 2));
        f.render_widget(ratatui::widgets::Paragraph::new(self.span(self.line, line)), Rect { y, height: 1, ..rect });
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

/// Texto em `n` colunas: cortado com `…` ou completado com espaços.
pub fn pad(s: &str, n: usize) -> String {
    let s = truncate(s, n);
    let len = s.chars().count();
    format!("{s}{}", " ".repeat(n.saturating_sub(len)))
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

/// Pasta dos temas do usuário.
pub fn user_dir() -> PathBuf {
    config::dir().join("themes")
}

/// Pastas de temas, na ordem de prioridade: os seus primeiro.
fn dirs() -> [PathBuf; 2] {
    [user_dir(), PathBuf::from(SYSTEM_DIR)]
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

/// Tema já ajustado pelas opções de aparência do config.
pub fn for_config(cfg: &config::Config) -> (Theme, Vec<String>) {
    let (mut theme, warnings) = load(&cfg.theme);
    theme.rounded = cfg.rounded_corners;
    if !cfg.theme_background {
        theme.bg = Color::Reset; // usa o fundo do terminal
    }
    (theme, warnings)
}

/// Nomes de todos os temas disponíveis: os que vêm com o app primeiro, depois os seus.
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = BUILTIN.iter().map(|(n, _)| n.to_string()).collect();
    let mut extra = Vec::new();
    for dir in dirs() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension() == Some("toml".as_ref()) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    if !names.iter().any(|n| n == stem) && !extra.iter().any(|n: &String| n == stem) {
                        extra.push(stem.to_string());
                    }
                }
            }
        }
    }
    extra.sort();
    names.extend(extra);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temas_embutidos_completos_e_sem_aviso() {
        for (name, text) in BUILTIN {
            let mut warnings = Vec::new();
            let theme = parse(name, text, &Theme::blank(), &mut warnings);
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
            let mut theme = theme;
            for (key, slot) in theme.slots() {
                assert_ne!(*slot, Color::Reset, "{name} sem a cor {key}");
            }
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
        assert!(find_in(&dirs, "papel").unwrap().contains("#b4451f")); // embutido
        assert_eq!(find_in(&dirs, "nao-existe"), None);
        assert_eq!(find_in(&dirs, "../user/devtator"), None); // só nome, nunca caminho
        fs::remove_dir_all(&tmp).unwrap();
    }
}
