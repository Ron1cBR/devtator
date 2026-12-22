//! O uso do Claude Code: quanto do contexto e dos limites do plano já foi.
//!
//! O Claude só conta isso para a status line dele. Então, ao abrir o Claude, o devtator se põe como a
//! status line daquela sessão (`claude --settings`), e o Claude chama `devtator --uso` a cada resposta.
//! Nada muda em `~/.claude`, e nada do que chega é gravado.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::style::{Color, Modifier};
use ratatui::text::Span;
use serde::Deserialize;

use crate::theme::{self, Theme};
use crate::{config, talks};

/// O devtator chamado pelo Claude: lê os dados na entrada e escreve a linha.
pub const FLAG: &str = "--uso";
/// De quantos em quantos segundos o Claude chama de novo quando está parado: o tempo que falta anda.
const EVERY: u32 = 60;
/// A partir de quantos por cento a cor avisa.
const HIGH: f64 = 75.0;
const FULL: f64 = 90.0;
/// O recuo que o Claude dá à linha, dos dois lados.
const MARGIN: usize = 4;

// ---- ligar ----

/// O comando que abre o Claude com o uso ligado. Os outros comandos voltam como vieram, e também o do
/// Claude se a pessoa já tiver uma status line ou um `--settings` dela.
pub fn watch(cmd: &str, dir: &Path) -> String {
    let taken = ["--settings", "-p", "--print"];
    let exe = std::env::current_exe().ok().and_then(|p| p.into_os_string().into_string().ok());
    match exe {
        Some(exe) if talks::is_claude(cmd) && !talks::has_arg(cmd, &taken) && !has_own(&talks::root(), dir) => {
            with(cmd, &exe)
        }
        _ => cmd.to_string(),
    }
}

fn with(cmd: &str, exe: &str) -> String {
    let run = format!("{} {FLAG}", quote(exe));
    let line = serde_json::json!({ "type": "command", "command": run, "refreshInterval": EVERY });
    let settings = serde_json::json!({ "statusLine": line }).to_string();
    // o Claude toma o lugar do sh, um processo a menos. Com `FOO=1` na frente o `exec` não funciona
    let exec = if cmd.split_whitespace().next().is_some_and(|word| word.contains('=')) { "" } else { "exec " };
    format!("{exec}{} --settings {}", cmd.trim_end(), quote(&settings))
}

/// Um argumento para o `sh`.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A pessoa já tem uma status line, dela ou do projeto? A do devtator tomaria o lugar.
fn has_own(root: &Path, dir: &Path) -> bool {
    let files = [root.join("settings.json"), dir.join(".claude/settings.json"), dir.join(".claude/settings.local.json")];
    files.iter().any(|file| fs::read_to_string(file).is_ok_and(|text| text.contains("\"statusLine\"")))
}

// ---- a linha ----

/// O que interessa do que o Claude manda. Qualquer parte pode faltar.
#[derive(Deserialize, Default)]
struct Report {
    /// Só vem depois da primeira pergunta nesta sessão.
    prompt_id: Option<String>,
    context_window: Option<Used>,
    rate_limits: Option<Limits>,
}

#[derive(Deserialize)]
struct Limits {
    five_hour: Option<Used>,
    seven_day: Option<Used>,
}

#[derive(Deserialize)]
struct Used {
    used_percentage: Option<f64>,
    /// Quando zera, em segundos desde 1970.
    resets_at: Option<f64>,
}

/// Lê os dados, escreve a linha e termina.
pub fn print() -> io::Result<()> {
    let mut text = Vec::new();
    io::stdin().read_to_end(&mut text)?;
    let report = serde_json::from_slice(&text).unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64());
    let cols = std::env::var("COLUMNS").ok().and_then(|c| c.parse().ok()).unwrap_or(usize::MAX);
    let config = config::load().ok().flatten().unwrap_or_default();
    let spans = line(&report, now, cols.saturating_sub(MARGIN), &theme::for_config(&config).0);
    writeln!(io::stdout(), "{}", ansi(&spans))
}

/// Uma parte da linha: o nome, a porcentagem e quanto falta para zerar.
type Part = (&'static str, f64, Option<String>);

/// `contexto 42%   5h 9% zera em 2h40   7d 39%`. Sem espaço, encurta o tempo e depois tira o contexto.
fn line<'a>(report: &Report, now: f64, cols: usize, t: &Theme) -> Vec<Span<'a>> {
    let left = |used: &Used| used.resets_at.map(|at| at - now).filter(|s| *s > 0.0).map(wait);
    let percent = |used: &Option<Used>| used.as_ref().and_then(|u| u.used_percentage);
    let limits = report.rate_limits.as_ref();
    let (five, seven) = (limits.map(|l| &l.five_hour), limits.map(|l| &l.seven_day));

    let mut parts: Vec<Part> = Vec::new();
    // ao continuar uma conversa, até a primeira resposta o Claude mede contra a janela inteira, e não até
    // o ponto em que compacta: o número sairia menor do que é
    if let Some(p) = percent(&report.context_window).filter(|_| report.prompt_id.is_some()) {
        parts.push(("contexto", p, None));
    }
    if let Some((used, p)) = five.and_then(|u| u.as_ref().zip(percent(u))) {
        parts.push(("5h", p, left(used)));
    }
    if let Some((used, p)) = seven.and_then(|u| u.as_ref().zip(percent(u))) {
        // a semana demora a zerar: quando, só interessa perto do fim
        parts.push(("7d", p, left(used).filter(|_| p >= HIGH)));
    }

    let long = spans(&parts, "   ", " zera em ", t);
    if width(&long) <= cols {
        return long;
    }
    let short = spans(&parts, "  ", " ", t);
    if width(&short) <= cols || parts.len() < 2 {
        return short;
    }
    parts.retain(|part| part.0 != "contexto");
    spans(&parts, "  ", " ", t)
}

fn width(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

fn spans<'a>(parts: &[Part], gap: &'static str, before: &str, t: &Theme) -> Vec<Span<'a>> {
    let mut out = Vec::new();
    for (name, percent, left) in parts {
        if !out.is_empty() {
            out.push(Span::raw(gap));
        }
        let value = format!("{percent:.0}%");
        let alert = match *percent {
            p if p >= FULL => Some(t.usage_full),
            p if p >= HIGH => Some(t.usage_high),
            _ => None,
        };
        out.push(t.span(alert.unwrap_or(t.muted), format!("{name} ")));
        out.push(alert.map_or(t.span(t.fg, value.clone()), |color| t.strong(color, value)));
        if let Some(left) = left {
            out.push(t.span(t.muted, format!("{before}{left}")));
        }
    }
    out
}

/// Quanto falta, arredondado para cima: `35min`, `2h40` ou `1d3h`.
fn wait(secs: f64) -> String {
    let min = (secs / 60.0).ceil() as u64;
    match (min / 1440, min / 60 % 24, min % 60) {
        (0, 0, m) => format!("{m}min"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h{m:02}"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d{h}h"),
    }
}

/// O texto com as cores em códigos do terminal.
fn ansi(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let bold = if span.style.add_modifier.contains(Modifier::BOLD) { ";1" } else { "" };
        match span.style.fg {
            Some(Color::Rgb(r, g, b)) => out += &format!("\x1b[0{bold};38;2;{r};{g};{b}m"),
            _ => out += &format!("\x1b[0{bold}m"),
        }
        out += &span.content;
    }
    out + "\x1b[0m"
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_797_967_200.0;

    fn text(json: &str, cols: usize) -> String {
        let t = theme::load(theme::DEFAULT).0;
        line(&serde_json::from_str(json).unwrap(), NOW, cols, &t).iter().map(|s| s.content.as_ref()).collect()
    }

    fn report(context: f64, five: f64, seven: f64) -> String {
        format!(
            r#"{{"prompt_id":"a","session_name":"\"five_hour\":{{\"used_percentage\":1}}","context_window":{{"used_percentage":{context},"current_usage":null}},
            "rate_limits":{{"five_hour":{{"used_percentage":{five},"resets_at":{}}},"seven_day":{{"used_percentage":{seven},"resets_at":{}}}}}}}"#,
            NOW + 9590.0, // 2h39m50
            NOW + 97_200.0
        )
    }

    #[test]
    fn mostra_contexto_e_limites() {
        assert_eq!(text(&report(42.0, 9.0, 39.0), 100), "contexto 42%   5h 9% zera em 2h40   7d 39%");
        assert_eq!(text(&report(42.0, 9.0, 78.4), 100), "contexto 42%   5h 9% zera em 2h40   7d 78% zera em 1d3h");
        // antes da primeira resposta, e com chave de API, faltam partes
        assert_eq!(text(r#"{"prompt_id":"a","context_window":{"used_percentage":3}}"#, 100), "contexto 3%");
        assert_eq!(text(r#"{"prompt_id":"a","context_window":{"used_percentage":null},"rate_limits":{}}"#, 100), "");
        assert_eq!(text("{}", 100), "");
        assert_eq!(text(&report(3.0, 9.0, 39.0).replace("prompt_id", "x"), 100), "5h 9% zera em 2h40   7d 39%");
        // já zerou: sem o tempo
        assert_eq!(text(r#"{"rate_limits":{"five_hour":{"used_percentage":9,"resets_at":10}}}"#, 100), "5h 9%");
    }

    #[test]
    fn cabe_em_qualquer_largura() {
        assert_eq!(text(&report(42.0, 9.0, 39.0), 42), "contexto 42%   5h 9% zera em 2h40   7d 39%");
        assert_eq!(text(&report(42.0, 9.0, 39.0), 41), "contexto 42%  5h 9% 2h40  7d 39%");
        assert_eq!(text(&report(42.0, 9.0, 39.0), 31), "5h 9% 2h40  7d 39%");
        assert_eq!(text(r#"{"prompt_id":"a","context_window":{"used_percentage":3}}"#, 0), "contexto 3%");
    }

    #[test]
    fn a_cor_avisa() {
        let t = theme::load(theme::DEFAULT).0;
        let spans = line(&serde_json::from_str(&report(74.9, 75.0, 90.0)).unwrap(), NOW, 100, &t);
        let color = |text: &str| spans.iter().find(|s| s.content == text).unwrap().style.fg.unwrap();
        assert_eq!((color("contexto "), color("5h "), color("7d ")), (t.muted, t.usage_high, t.usage_full));
        assert_eq!((color("5h "), color("90%")), (t.usage_high, t.usage_full));
        assert_eq!(ansi(&[Span::raw("a"), t.strong(Color::Rgb(1, 2, 3), "b")]), "\x1b[0ma\x1b[0;1;38;2;1;2;3mb\x1b[0m");
    }

    #[test]
    fn quanto_falta() {
        let cases = [(1.0, "1min"), (2100.0, "35min"), (3600.0, "1h"), (3601.0, "1h01"), (9600.0, "2h40"), (86400.0, "1d"), (97200.0, "1d3h")];
        for (secs, want) in cases {
            assert_eq!(wait(secs), want);
        }
    }

    #[test]
    fn liga_so_no_claude() {
        let dir = std::env::temp_dir().join(format!("devtator-uso-{}", std::process::id()));
        fs::create_dir_all(dir.join(".claude")).unwrap();
        for cmd in ["codex --yolo", "kiro-cli chat", "cat", "claude --settings x.json", "claude --settings={}", "claude -p oi", "claude | tee log"] {
            assert_eq!(watch(cmd, &dir), cmd);
        }
        // o que o sh entende é o que o Claude tem que receber, mesmo com aspas e espaços no caminho
        let exe = "/tmp/pasta d'água/devtator";
        let cmd = with("claude --model=opus ", exe);
        assert!(cmd.starts_with("exec claude --model=opus --settings '{"));
        assert!(with("FOO=1 claude", exe).starts_with("FOO=1 claude --settings '"));
        let args = cmd.strip_prefix("exec claude").unwrap();
        let out = std::process::Command::new("sh").arg("-c").arg(format!("printf '%s\\n' {args}")).output().unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        let json: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        assert_eq!(json["statusLine"]["command"], r"'/tmp/pasta d'\''água/devtator' --uso");

        // quem já tem a sua fica com ela
        assert!(!has_own(&dir, &dir));
        fs::write(dir.join(".claude/settings.local.json"), r#"{"statusLine":{"type":"command"}}"#).unwrap();
        assert!(has_own(&dir.join("nada"), &dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
