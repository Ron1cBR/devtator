//! Identidade visual: o tema carregado de arquivo e as peças visuais.
//! Nenhuma tela usa cor fixa: toda cor sai daqui.

use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use ratatui::Frame;
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear};

use crate::config;

/// Temas que vêm com o devtator. O primeiro é o padrão e a reserva das cores que faltarem.
const BUILTIN: [(&str, &str); 7] = [
    ("devtator", include_str!("../themes/devtator.toml")),
    ("devtator-claro", include_str!("../themes/devtator-claro.toml")),
    ("brasa", include_str!("../themes/brasa.toml")),
    ("floresta", include_str!("../themes/floresta.toml")),
    ("papel", include_str!("../themes/papel.toml")),
    ("meia-noite", include_str!("../themes/meia-noite.toml")),
    ("ciano", include_str!("../themes/ciano.toml")),
];
pub const DEFAULT: &str = BUILTIN[0].0;
/// Quantas cores diferentes um projeto pode ter no header.
pub const PROJECT_COLORS: usize = 8;
/// Onde o `.deb` instala os temas, para você copiar e editar.
#[cfg(unix)]
const SYSTEM_DIR: &str = "/usr/share/devtator/themes";

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub select: Color,
    /// Fundo do texto selecionado com o mouse.
    pub marked: Color,
    pub ok: Color,
    pub warn: Color,
    pub error: Color,
    /// Linhas novas e removidas no diff.
    pub added: Color,
    pub removed: Color,
    /// Fundo das linhas novas e removidas, e do trecho exato que mudou nelas.
    pub added_line: Color,
    pub added_text: Color,
    pub removed_line: Color,
    pub removed_text: Color,
    /// Uso do Claude: tranquilo, perto do limite e quase nele.
    pub usage_low: Color,
    pub usage_high: Color,
    pub usage_full: Color,
    /// Cores do código no diff.
    pub keyword: Color,
    pub control: Color,
    pub function: Color,
    pub string: Color,
    pub number: Color,
    pub comment: Color,
    pub kind: Color,
    pub variable: Color,
    /// Cores dos projetos no header.
    pub projects: [Color; PROJECT_COLORS],
    /// O `bg` do arquivo, mesmo quando o fundo pintado é o do terminal. As misturas de cor usam este.
    pub paper: Color,
    /// Vem da opção `rounded_corners`, não do arquivo do tema.
    pub rounded: bool,
}

impl Theme {
    fn blank() -> Self {
        let c = Color::Reset;
        Self {
            bg: c,
            fg: c,
            muted: c,
            line: c,
            accent: c,
            select: c,
            marked: c,
            ok: c,
            warn: c,
            error: c,
            added: c,
            removed: c,
            added_line: c,
            added_text: c,
            removed_line: c,
            removed_text: c,
            usage_low: c,
            usage_high: c,
            usage_full: c,
            keyword: c,
            control: c,
            function: c,
            string: c,
            number: c,
            comment: c,
            kind: c,
            variable: c,
            projects: [c; PROJECT_COLORS],
            paper: c,
            rounded: true,
        }
    }

    /// Nome no arquivo de cada cor.
    fn slots(&mut self) -> [(&'static str, &mut Color); 27 + PROJECT_COLORS] {
        let [p1, p2, p3, p4, p5, p6, p7, p8] = &mut self.projects;
        [
            ("bg", &mut self.bg),
            ("fg", &mut self.fg),
            ("muted", &mut self.muted),
            ("line", &mut self.line),
            ("accent", &mut self.accent),
            ("select", &mut self.select),
            ("marked", &mut self.marked),
            ("ok", &mut self.ok),
            ("warn", &mut self.warn),
            ("error", &mut self.error),
            ("added", &mut self.added),
            ("removed", &mut self.removed),
            ("added_line", &mut self.added_line),
            ("added_text", &mut self.added_text),
            ("removed_line", &mut self.removed_line),
            ("removed_text", &mut self.removed_text),
            ("usage_low", &mut self.usage_low),
            ("usage_high", &mut self.usage_high),
            ("usage_full", &mut self.usage_full),
            ("keyword", &mut self.keyword),
            ("control", &mut self.control),
            ("function", &mut self.function),
            ("string", &mut self.string),
            ("number", &mut self.number),
            ("comment", &mut self.comment),
            ("type", &mut self.kind),
            ("variable", &mut self.variable),
            ("project_1", p1),
            ("project_2", p2),
            ("project_3", p3),
            ("project_4", p4),
            ("project_5", p5),
            ("project_6", p6),
            ("project_7", p7),
            ("project_8", p8),
        ]
    }

    // ---- peças visuais ----

    /// O texto selecionado com o mouse: uma cor só, sem as do código nem as do programa.
    pub fn mark(&self, cell: &mut Cell) {
        cell.modifier.remove(Modifier::REVERSED | Modifier::DIM);
        (cell.fg, cell.bg) = (self.fg, self.marked);
    }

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
        self.strong(self.fg, s)
    }

    /// Texto em negrito nesta cor.
    pub fn strong<'a>(&self, color: Color, s: impl Into<Cow<'a, str>>) -> Span<'a> {
        Span::styled(s, Style::new().fg(color).add_modifier(Modifier::BOLD))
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

    /// Dica de teclas, toda apagada: `enter abre   esc volta`.
    pub fn keys(&self, pairs: &[(&str, &str)]) -> Line<'static> {
        let text: Vec<String> = pairs.iter().map(|(key, desc)| format!("{key} {desc}")).collect();
        Line::from(self.span(self.muted, text.join("   ")))
    }

    /// Nome com as letras que casaram com a busca em destaque.
    pub fn highlighted(&self, name: &str, positions: &[usize], base: Style) -> Vec<Span<'static>> {
        let hit = Style::new().fg(self.accent).add_modifier(Modifier::BOLD);
        name.chars()
            .enumerate()
            .map(|(k, c)| Span::styled(c.to_string(), if positions.contains(&k) { hit } else { base }))
            .collect()
    }

    /// Caminho de um resultado em até `max` colunas: pastas de cima apagadas, nome no estilo `name`
    /// e as letras que casaram sublinhadas.
    /// Se não couber, corta o começo do caminho. Se nem o nome couber, corta o fim dele.
    pub fn path(&self, path: &str, positions: &[usize], name: Style, max: usize) -> Line<'static> {
        let chars: Vec<char> = path.chars().collect();
        let start = chars.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
        let room = max.saturating_sub(1); // o `…` ocupa uma coluna
        let (range, before, after) = if chars.len() <= max {
            (0..chars.len(), "", "")
        } else if chars.len() - start <= room {
            (chars.len() - room..chars.len(), "…", "")
        } else {
            (start..start + room, "", "…")
        };
        let mut out = vec![self.span(self.muted, before)];
        out.extend(range.map(|k| {
            let style = match k {
                _ if positions.contains(&k) => name.add_modifier(Modifier::UNDERLINED),
                _ if k < start => Style::new().fg(self.muted),
                _ => name,
            };
            Span::styled(chars[k].to_string(), style)
        }));
        out.push(self.span(self.muted, after));
        Line::from(out)
    }

    /// Cor apagada atrás do menu: vira cinza e se aproxima do fundo.
    fn dim_color(&self, c: Color) -> Color {
        let Some([r, g, b]) = rgb(c) else { return c };
        let y = (0.3 * r as f32 + 0.59 * g as f32 + 0.11 * b as f32) as u8;
        mix(Color::Rgb(y, y, y), self.paper, 0.76)
    }

    /// Apaga tudo o que já está desenhado, para o menu aparecer por cima.
    pub fn dim(&self, buf: &mut Buffer) {
        // células vizinhas quase sempre têm a mesma cor: a conta só é feita quando ela muda
        let mut fg = (Color::Reset, self.dim_color(self.fg));
        let mut bg = (Color::Reset, Color::Reset);
        for cell in &mut buf.content {
            if cell.fg != fg.0 {
                fg = (cell.fg, self.dim_color(if cell.fg == Color::Reset { self.fg } else { cell.fg }));
            }
            if cell.bg != bg.0 {
                bg = (cell.bg, self.dim_color(cell.bg));
            }
            (cell.fg, cell.bg) = (fg.1, bg.1);
        }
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

/// Corta o texto em `max` colunas, com `…` no fim. Conta certo os emojis e as letras largas.
pub fn cut(s: &str, max: usize) -> String {
    let width = |s: &str| Span::raw(s).width();
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = truncate(s, max);
    while width(&out) > max {
        out.pop();
        if out.pop().is_none() {
            break;
        }
        out.push('…');
    }
    out
}

/// Texto em `n` colunas: cortado com `…` ou completado com espaços.
pub fn pad(s: &str, n: usize) -> String {
    let s = truncate(s, n);
    let len = s.chars().count();
    format!("{s}{}", " ".repeat(n.saturating_sub(len)))
}

// ---- mistura de cores ----

/// Cor em RGB. As 256 cores do terminal usam a tabela padrão do xterm. None = cor do terminal.
fn rgb(c: Color) -> Option<[u8; 3]> {
    const BASE: [[u8; 3]; 16] = [
        [0, 0, 0], [205, 0, 0], [0, 205, 0], [205, 205, 0], [0, 0, 238], [205, 0, 205], [0, 205, 205], [229, 229, 229],
        [127, 127, 127], [255, 0, 0], [0, 255, 0], [255, 255, 0], [92, 92, 255], [255, 0, 255], [0, 255, 255], [255, 255, 255],
    ];
    match c {
        Color::Rgb(r, g, b) => Some([r, g, b]),
        Color::Indexed(i @ 0..16) => Some(BASE[i as usize]),
        Color::Indexed(i @ 16..232) => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            let i = i - 16;
            Some([level(i / 36), level(i / 6 % 6), level(i % 6)])
        }
        Color::Indexed(i) => Some([8 + (i - 232) * 10; 3]),
        _ => None,
    }
}

/// `k` de 0 (só `a`) a 1 (só `b`). Se uma delas for a cor do terminal, fica `a`.
pub fn mix(a: Color, b: Color, k: f32) -> Color {
    let (Some(x), Some(y)) = (rgb(a), rgb(b)) else { return a };
    let m = |i: usize| (x[i] as f32 + (y[i] as f32 - x[i] as f32) * k).round() as u8;
    Color::Rgb(m(0), m(1), m(2))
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

/// O tema embutido `i` de `BUILTIN`.
fn builtin(i: usize) -> Theme {
    parse(BUILTIN[i].0, BUILTIN[i].1, &Theme::blank(), &mut Vec::new())
}

fn is_light(c: Color) -> bool {
    rgb(c).is_some_and(|[r, g, b]| 3 * r as u32 + 6 * g as u32 + b as u32 > 1280)
}

/// Pasta dos temas do usuário.
pub fn user_dir() -> PathBuf {
    config::dir().join("themes")
}

/// Pastas de temas, na ordem de prioridade: os seus primeiro.
fn dirs() -> Vec<PathBuf> {
    vec![
        user_dir(),
        #[cfg(unix)]
        PathBuf::from(SYSTEM_DIR),
    ]
}

/// Texto do tema: arquivo da primeira pasta que tiver, senão o embutido.
fn find_in(dirs: &[PathBuf], name: &str) -> Option<String> {
    if name.is_empty() || name.contains(std::path::is_separator) {
        return None; // é um nome, não um caminho
    }
    dirs.iter()
        .find_map(|d| fs::read_to_string(d.join(format!("{name}.toml"))).ok())
        .or_else(|| BUILTIN.iter().find(|(n, _)| *n == name).map(|(_, t)| t.to_string()))
}

/// Carrega o tema pelo nome. Nunca falha: o que der errado vira aviso e usa o `devtator`.
pub fn load(name: &str) -> (Theme, Vec<String>) {
    let base = builtin(0);
    let mut warnings = Vec::new();
    let theme = match find_in(&dirs(), name) {
        Some(text) => {
            let theme = parse(name, &text, &base, &mut warnings);
            // num fundo claro, as cores que faltarem vêm do devtator-claro: as escuras sumiriam
            if is_light(theme.bg) { parse(name, &text, &builtin(1), &mut Vec::new()) } else { theme }
        }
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
    theme.paper = theme.bg;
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
    fn corta_o_caminho_e_mantem_o_nome() {
        let t = builtin(0);
        let name = Style::new().fg(t.fg);
        let text = |max| -> String { t.path("grupo/sub/projeto", &[], name, max).iter().map(|s| s.content.as_ref()).collect() };
        assert_eq!(text(17), "grupo/sub/projeto");
        assert_eq!(text(12), "…sub/projeto");
        assert_eq!(text(8), "…projeto");
        assert_eq!(text(5), "proj…"); // nem o nome cabe
        assert_eq!(text(0), "…");
        let line = t.path("grupo/api", &[6], name, 20);
        assert_eq!(line.spans[1].style.fg, Some(t.muted)); // pasta de cima
        assert!(line.spans[7].style.add_modifier.contains(Modifier::UNDERLINED)); // letra que casou
        assert_eq!(line.spans[8].style, name);
    }

    #[test]
    fn apaga_em_direcao_ao_fundo() {
        let mut t = builtin(0);
        t.paper = t.bg;
        assert_eq!(mix(Color::Rgb(0, 0, 0), Color::Rgb(200, 100, 50), 0.5), Color::Rgb(100, 50, 25));
        assert_eq!(mix(Color::Reset, t.bg, 0.5), Color::Reset);
        assert_eq!(t.dim_color(Color::Reset), Color::Reset);
        let Color::Rgb(r, g, b) = t.dim_color(Color::Indexed(196)) else { panic!() };
        assert!(r.abs_diff(g) < 4 && g.abs_diff(b) < 8 && r < 0x40, "{r} {g} {b}"); // cinza escuro
    }

    #[test]
    fn le_cores() {
        assert_eq!(parse_color("#5fd7ff"), Some(Color::Rgb(0x5f, 0xd7, 0xff)));
        assert_eq!(parse_color("default"), Some(Color::Reset));
        assert_eq!(parse_color("azul"), None);
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#gggggg"), None);

        let base = builtin(0);
        let mut warnings = Vec::new();
        let theme = parse("meu", "accent = \"#ff0000\"\nfg = \"azul\"\n", &base, &mut warnings);
        assert_eq!(theme.accent, Color::Rgb(0xff, 0, 0)); // cor do arquivo
        assert_eq!(theme.bg, base.bg); // faltando: usa a do devtator
        assert_eq!(theme.fg, base.fg); // inválida: usa a do devtator
        assert_eq!(warnings.len(), 1);

        assert!(is_light(builtin(1).bg) && is_light(Color::Rgb(0xf4, 0xef, 0xe4)) && !is_light(base.bg));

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
