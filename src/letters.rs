//! O logo em blocos e as letras grandes de 3 linhas.

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;

use crate::theme::{Theme, mix};

const LOGO: [&str; 6] = [
    "██████╗ ███████╗██╗   ██╗████████╗ █████╗ ████████╗ ██████╗ ██████╗ ",
    "██╔══██╗██╔════╝██║   ██║╚══██╔══╝██╔══██╗╚══██╔══╝██╔═══██╗██╔══██╗",
    "██║  ██║█████╗  ██║   ██║   ██║   ███████║   ██║   ██║   ██║██████╔╝",
    "██║  ██║██╔══╝  ╚██╗ ██╔╝   ██║   ██╔══██║   ██║   ██║   ██║██╔══██╗",
    "██████╔╝███████╗ ╚████╔╝    ██║   ██║  ██║   ██║   ╚██████╔╝██║  ██║",
    "╚═════╝ ╚══════╝  ╚═══╝     ╚═╝   ╚═╝  ╚═╝   ╚═╝    ╚═════╝ ╚═╝  ╚═╝",
];
/// Coluna do olho: o cursor que pisca dentro do O.
const LOGO_EYE: u16 = 55;
/// Largura do logo em blocos. É também a largura do conteúdo das telas.
pub const WIDTH: u16 = 68;
/// Nome para a busca e para o logo de terminal estreito.
pub const NAME: &str = "devtator";

/// Escreve a partir de (x, y), só dentro da tela.
pub fn put(buf: &mut Buffer, x: u16, y: u16, line: impl Into<Line<'static>>) {
    let area = buf.area;
    if x < area.right() && y < area.bottom() {
        buf.set_line(x, y, &line.into(), area.right() - x);
    }
}

/// As `w` células a partir de (x, y), para mexer em muitas sem procurar uma por uma.
pub fn row_mut(buf: &mut Buffer, x: u16, y: u16, w: u16) -> &mut [Cell] {
    if w == 0 {
        return &mut [];
    }
    let start = buf.index_of(x, y);
    &mut buf.content[start..start + w as usize]
}

/// Coluna para centralizar `w` colunas.
pub fn center(area: Rect, w: u16) -> u16 {
    area.x + area.width.saturating_sub(w) / 2
}

/// As 3 linhas de uma letra, separadas por `|`. Símbolo sem desenho vira um traço.
fn glyph(c: char) -> &'static str {
    match c.to_ascii_uppercase() {
        'A' | 'á' | 'à' | 'ã' | 'â' | 'Á' | 'À' | 'Ã' | 'Â' => "╔═╗|╠═╣|╩ ╩",
        'B' => "╔╗ |╠╩╗|╚═╝",
        'C' | 'ç' | 'Ç' => "╔═╗|║  |╚═╝",
        'D' => "╦═╗|║ ║|╩═╝",
        'E' | 'é' | 'ê' | 'É' | 'Ê' => "╔═╗|║╣ |╚═╝",
        'F' => "╔═╗|╠╣ |╚  ",
        'G' => "╔═╗|║ ╦|╚═╝",
        'H' => "╦ ╦|╠═╣|╩ ╩",
        'I' | 'í' | 'Í' => "╦|║|╩",
        'J' => " ╦| ║|╚╝",
        'K' => "╦╔═|╠╩╗|╩ ╩",
        'L' => "╦  |║  |╩═╝",
        'M' => "╔╦╗|║║║|╩ ╩",
        'N' => "╔╗╔|║║║|╝╚╝",
        'O' | '0' | 'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => "╔═╗|║ ║|╚═╝",
        'P' => "╔═╗|╠═╝|╩  ",
        'Q' => "╔═╗ |║═╬╗|╚═╝╚",
        'R' => "╦═╗|╠╦╝|╩╚═",
        'S' | '5' => "╔═╗|╚═╗|╚═╝",
        'T' => "╔╦╗| ║ | ╩ ",
        'U' | 'ú' | 'Ú' => "╦ ╦|║ ║|╚═╝",
        'V' => "╦  ╦|╚╗╔╝| ╚╝ ",
        'W' => "╦ ╦|║║║|╚╩╝",
        'X' => "═╗ ╦|╔╩╦╝|╩ ╚═",
        'Y' => "╦ ╦|╚╦╝| ╩ ",
        'Z' | '2' => "╔═╗|╔═╝|╚═╝",
        '1' => "╗|║|╩",
        '3' => "╔═╗| ═╣|╚═╝",
        '4' => "╦ ╦|╚═╣|  ╩",
        '6' => "╔═╗|╠═╗|╚═╝",
        '7' => "═╗| ║| ╩",
        '8' => "╔═╗|╠═╣|╚═╝",
        '9' => "╔═╗|╚═╣|╚═╝",
        '_' => "  |  |══",
        '.' => " | |▄",
        ' ' => "  |  |  ",
        _ => "  |══|  ",
    }
}

/// Texto em letras de 3 linhas, com uma coluna entre as letras.
pub fn big(text: &str) -> [String; 3] {
    std::array::from_fn(|row| {
        let parts: Vec<&str> = text.chars().map(|c| glyph(c).split('|').nth(row).unwrap_or("")).collect();
        parts.join(" ")
    })
}

pub fn big_width(text: &str) -> u16 {
    big(text)[0].chars().count() as u16
}

/// O mesmo desenho com linha simples, para o que não está selecionado.
fn thin(s: &str) -> String {
    let (double, single) = ("╔╗╚╝═║╠╣╦╩╬", "┌┐└┘─│├┤┬┴┼");
    s.chars().map(|c| double.chars().position(|d| d == c).and_then(|i| single.chars().nth(i)).unwrap_or(c)).collect()
}

/// Letras grandes. `on` = selecionado: linha dupla no destaque; senão, linha simples apagada.
pub fn word(buf: &mut Buffer, t: &Theme, x: u16, y: u16, text: &str, on: bool) {
    for (row, line) in (0..).zip(big(text)) {
        put(buf, x, y + row, if on { t.span(t.accent, line) } else { t.span(t.muted, thin(&line)) });
    }
}

/// O nome em letras de 3 linhas, com o olho piscando dentro do O.
pub fn name(buf: &mut Buffer, t: &Theme, x: u16, y: u16, eye: bool) {
    word(buf, t, x, y, NAME, true);
    if eye {
        put(buf, x + big_width("devtat") + 2, y + 1, t.span(t.accent, "█"));
    }
}

/// Tamanho do logo que cabe em `cols` colunas.
pub fn logo_size(cols: u16) -> (u16, u16) {
    if cols >= WIDTH + 6 { (WIDTH, 6) } else { (big_width(NAME), 3) }
}

/// O logo com a versão embaixo, à direita.
pub fn logo(buf: &mut Buffer, t: &Theme, x: u16, y: u16, eye: bool) {
    let (w, h) = logo_size(buf.area.width);
    if h == 3 {
        name(buf, t, x, y, eye);
    } else {
        for (row, text) in (0..).zip(LOGO) {
            // do destaque ao cinza, de cima para baixo
            let block = mix(t.accent, t.line, row as f32 * 0.21);
            for (col, c) in (0..).zip(text.chars()).filter(|(_, c)| *c != ' ') {
                put(buf, x + col, y + row, t.span(if c == '█' { block } else { t.line }, c.to_string()));
            }
        }
        if eye {
            put(buf, x + LOGO_EYE, y + 2, t.span(t.accent, "▄"));
            put(buf, x + LOGO_EYE, y + 3, t.span(t.accent, "▀"));
        }
    }
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let style = Style::new().fg(t.accent).add_modifier(Modifier::BOLD | Modifier::ITALIC);
    put(buf, x + w - version.len() as u16 - 1, y + h, ratatui::text::Span::styled(version, style));
}

/// Limpa um retângulo, para o menu não se misturar com o fundo.
pub fn blank(buf: &mut Buffer, t: &Theme, rect: Rect) {
    let rect = rect.intersection(buf.area);
    for pos in rect.positions() {
        buf[pos].reset();
        buf[pos].set_bg(if t.bg == Color::Reset { Color::Reset } else { t.bg });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letras_tem_linhas_do_mesmo_tamanho() {
        for c in ('a'..='z').chain('0'..='9').chain("-_. ç@".chars()) {
            let widths: Vec<usize> = glyph(c).split('|').map(|l| l.chars().count()).collect();
            assert!(widths.len() == 3 && widths.iter().all(|w| *w == widths[0]), "{c}: {widths:?}");
        }
        for line in LOGO {
            assert_eq!(line.chars().count(), WIDTH as usize);
        }
        assert_eq!(big("ab")[0], "╔═╗ ╔╗ ");
        assert_eq!(thin("╔═╗║▄"), "┌─┐│▄");
    }
}
