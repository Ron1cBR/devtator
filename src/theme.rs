//! Cores e peças visuais compartilhadas. Os valores são os mesmos de `docs/ui/preview.html`.

use std::borrow::Cow;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding};

pub const ACCENT: Color = Color::Rgb(0x5f, 0xd7, 0xff);
pub const BORDER: Color = Color::Rgb(0x4e, 0x4e, 0x4e);
pub const MUTED: Color = Color::Rgb(0x80, 0x80, 0x80);
pub const OK: Color = Color::Rgb(0x87, 0xd7, 0x87);
pub const ERROR: Color = Color::Rgb(0xff, 0x5f, 0x5f);
pub const SELECTED_BG: Color = Color::Rgb(0x26, 0x26, 0x26);
pub const STRONG: Color = Color::Rgb(0xee, 0xee, 0xee);

pub fn strong() -> Style {
    Style::new().fg(STRONG).add_modifier(Modifier::BOLD)
}

pub fn accent<'a>(s: impl Into<Cow<'a, str>>) -> Span<'a> {
    Span::styled(s, Style::new().fg(ACCENT))
}

pub fn muted<'a>(s: impl Into<Cow<'a, str>>) -> Span<'a> {
    Span::styled(s, Style::new().fg(MUTED))
}

pub fn ok<'a>(s: impl Into<Cow<'a, str>>) -> Span<'a> {
    Span::styled(s, Style::new().fg(OK))
}

pub fn error<'a>(s: impl Into<Cow<'a, str>>) -> Span<'a> {
    Span::styled(s, Style::new().fg(ERROR))
}

/// Nome com as letras que casaram com a busca em destaque.
pub fn highlighted(name: &str, positions: &[usize], base: Style) -> Vec<Span<'static>> {
    let hit = Style::new().fg(ACCENT).add_modifier(Modifier::BOLD);
    name.chars()
        .enumerate()
        .map(|(k, c)| Span::styled(c.to_string(), if positions.contains(&k) { hit } else { base }))
        .collect()
}

/// Caixa com borda arredondada e título embutido na borda (estilo btop).
pub fn panel<'a>(title: impl Into<Line<'a>>, focus: bool) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(if focus { ACCENT } else { BORDER }))
        .title_top(title.into().style(strong()))
        .padding(Padding::horizontal(1))
}

/// Rodapé de teclas: tecla em destaque, descrição em cinza.
pub fn keys(pairs: &[(&str, &str)]) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, desc)) in pairs.iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw("   "));
        }
        spans.push(accent(key.to_string()));
        spans.push(Span::raw(" "));
        spans.push(muted(desc.to_string()));
    }
    spans.push(Span::raw(" "));
    Line::from(spans)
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
