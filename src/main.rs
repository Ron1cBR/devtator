use std::fs;
use std::io::{self, IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use ratatui::DefaultTerminal;
use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{List, ListState, Paragraph};
use serde::{Deserialize, Serialize};

const DEFAULT_BASE: &str = "/var/www";
const DEFAULT_HARNESS: &str = "claude --dangerously-skip-permissions";
const MAX_RECENTS: usize = 20;

#[derive(Serialize, Deserialize)]
struct Config {
    base_dir: String,
    harness: String,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn config_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => home().join(".config"),
    }
    .join("devtator")
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// Arquivo ausente = None (primeiro uso). Arquivo inválido = erro, para nunca sobrescrever o que você editou.
fn load_config(path: &Path) -> io::Result<Option<Config>> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(None), // arquivo vazio = primeiro uso
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn ask(question: &str, default: &str) -> io::Result<String> {
    print!("{question} [{default}]: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    if io::stdin().read_line(&mut answer)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "configuração cancelada"));
    }
    let answer = answer.trim();
    Ok(if answer.is_empty() { default } else { answer }.to_string())
}

fn setup(path: &Path, previous: Option<Config>) -> io::Result<Config> {
    let (base_default, harness_default) = match &previous {
        Some(c) => (c.base_dir.as_str(), c.harness.as_str()),
        None => (DEFAULT_BASE, DEFAULT_HARNESS),
    };
    println!("Configuração do devtator (Enter aceita o valor entre colchetes)");
    let base_dir = loop {
        let answer = ask("Pasta base dos projetos", base_default)?;
        match fs::canonicalize(expand_home(&answer)) {
            Ok(dir) if dir.is_dir() => break dir.to_string_lossy().into_owned(),
            _ => println!("Pasta não encontrada: {answer}"),
        }
    };
    let harness = ask("Comando do harness", harness_default)?;
    let config = Config { base_dir, harness };
    fs::create_dir_all(config_dir())?;
    fs::write(path, toml::to_string(&config).map_err(io::Error::other)?)?;
    println!("Salvo em {}", path.display());
    Ok(config)
}

fn load_recents(path: &Path) -> Vec<PathBuf> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn save_recent(path: &Path, mut recents: Vec<PathBuf>, dir: &Path) -> io::Result<()> {
    recents.retain(|r| r != dir);
    recents.insert(0, dir.to_path_buf());
    recents.truncate(MAX_RECENTS);
    let text: String = recents.iter().map(|r| format!("{}\n", r.display())).collect();
    fs::write(path, text)
}

/// Letras da busca na mesma ordem dentro do nome, sem diferenciar maiúsculas.
/// Menor é melhor: soma dos saltos entre as letras + posição da primeira. None = não casa.
fn fuzzy_score(query: &str, name: &str) -> Option<usize> {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pos, mut score, mut last) = (0, 0, None);
    for q in query.to_lowercase().chars() {
        let found = pos + name[pos..].iter().position(|&c| c == q)?;
        score += match last {
            Some(l) => found - l - 1,
            None => found,
        };
        last = Some(found);
        pos = found + 1;
    }
    Some(score)
}

struct App {
    base: PathBuf,
    cwd: PathBuf,
    recents: Vec<PathBuf>,
    entries: Vec<String>,
    query: String,
    filtered: Vec<usize>,
    state: ListState,
}

impl App {
    /// Lê as subpastas de `cwd` (recentes primeiro, depois alfabética) e limpa o filtro.
    fn load(&mut self, select: Option<&str>) {
        // ponytail: nomes que não são UTF-8 ficam de fora
        let mut entries: Vec<String> = fs::read_dir(&self.cwd)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        entries.sort();
        entries.sort_by_key(|n| {
            let path = self.cwd.join(n);
            self.recents.iter().position(|r| *r == path).unwrap_or(usize::MAX)
        });
        self.entries = entries;
        self.query.clear();
        self.refilter();
        if let Some(name) = select {
            if let Some(i) = self.filtered.iter().position(|&i| self.entries[i] == name) {
                self.state.select(Some(i));
            }
        }
    }

    fn refilter(&mut self) {
        let mut hits: Vec<(usize, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, n)| fuzzy_score(&self.query, n).map(|s| (s, i)))
            .collect();
        hits.sort_by_key(|&(score, _)| score); // estável: empate mantém a ordem dos recentes
        self.filtered = hits.into_iter().map(|(_, i)| i).collect();
        self.state.select(if self.filtered.is_empty() { None } else { Some(0) });
    }

    fn selected(&self) -> Option<PathBuf> {
        self.state.selected().map(|i| self.cwd.join(&self.entries[self.filtered[i]]))
    }

    fn enter(&mut self) {
        if let Some(path) = self.selected() {
            self.cwd = path;
            self.load(None);
        }
    }

    fn up(&mut self) {
        if self.cwd == self.base {
            return;
        }
        let child = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
        self.cwd.pop();
        self.load(child.as_deref());
    }

    fn step(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let len = self.filtered.len() as isize;
        let i = self.state.selected().unwrap_or(0) as isize;
        self.state.select(Some((i + delta).rem_euclid(len) as usize));
    }
}

fn draw(f: &mut Frame, app: &mut App) {
    let [header, body, footer] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0), Constraint::Length(1)])
            .areas(f.area());

    let prompt = Line::from(vec![
        app.cwd.display().to_string().bold(),
        "  › ".dark_gray(),
        app.query.clone().into(),
        "▏".dark_gray(),
    ]);
    f.render_widget(Paragraph::new(prompt), header);

    if app.entries.is_empty() {
        f.render_widget(Paragraph::new("  sem subpastas: Enter abre esta pasta".dark_gray()), body);
    } else if app.filtered.is_empty() {
        f.render_widget(Paragraph::new("  nada encontrado".dark_gray()), body);
    } else {
        let items: Vec<&str> = app.filtered.iter().map(|&i| app.entries[i].as_str()).collect();
        let list = List::new(items)
            .highlight_style(Style::new().reversed())
            .highlight_symbol("› ");
        f.render_stateful_widget(list, body, &mut app.state);
    }

    let help = "Enter abrir   → ou / entrar   ← voltar   Esc sair";
    f.render_widget(Paragraph::new(help.dark_gray()), footer);
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<Option<PathBuf>> {
    loop {
        terminal.draw(|f| draw(f, app))?;
        let Event::Key(key) = event::read()? else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match key.code {
            KeyCode::Esc => return Ok(None),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(None),
            KeyCode::Enter => {
                if let Some(path) = app.selected() {
                    return Ok(Some(path));
                }
                if app.entries.is_empty() {
                    return Ok(Some(app.cwd.clone()));
                }
            }
            KeyCode::Right | KeyCode::Char('/') => app.enter(),
            KeyCode::Left => app.up(),
            KeyCode::Backspace if app.query.is_empty() => app.up(),
            KeyCode::Backspace => {
                app.query.pop();
                app.refilter();
            }
            KeyCode::Up => app.step(-1),
            KeyCode::Down => app.step(1),
            KeyCode::Char(c) => {
                app.query.push(c);
                app.refilter();
            }
            _ => {}
        }
    }
}

fn main() -> std::process::ExitCode {
    if let Err(e) = real_main() {
        eprintln!("devtator: {e}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

fn real_main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--version") || has("-V") {
        println!("devtator {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let config_path = config_dir().join("config.toml");
    let recents_path = config_dir().join("recentes.txt");
    let config = if has("--config") {
        setup(&config_path, load_config(&config_path).ok().flatten())?
    } else {
        match load_config(&config_path)? {
            Some(c) => c,
            None => setup(&config_path, None)?,
        }
    };
    let base = fs::canonicalize(expand_home(&config.base_dir))
        .map_err(|e| io::Error::new(e.kind(), format!("pasta base {}: {e}", config.base_dir)))?;

    let mut app = App {
        cwd: base.clone(),
        base,
        recents: load_recents(&recents_path),
        entries: Vec::new(),
        query: String::new(),
        filtered: Vec::new(),
        state: ListState::default(),
    };
    app.load(None);

    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("devtator precisa rodar num terminal"));
    }
    let mut terminal = ratatui::init();
    let chosen = run(&mut terminal, &mut app);
    ratatui::restore();
    let Some(dir) = chosen? else { return Ok(()) };

    // ponytail: recentes são conveniência, falha ao gravar não impede abrir o harness
    let _ = save_recent(&recents_path, app.recents, &dir);
    // exec troca este processo pelo harness: quando ele fecha, sobra só o shell
    let err = Command::new("sh")
        .arg("-c")
        .arg(&config.harness)
        .current_dir(&dir)
        .env("PWD", &dir)
        .exec();
    Err(io::Error::new(err.kind(), format!("falha ao abrir o harness: {err}")))
}

#[cfg(test)]
mod tests {
    use super::fuzzy_score;

    #[test]
    fn fuzzy() {
        assert!(fuzzy_score("cfl", "confluenti").is_some());
        assert!(fuzzy_score("CONFL", "confluenti").is_some());
        assert_eq!(fuzzy_score("xyz", "confluenti"), None);
        assert_eq!(fuzzy_score("lfc", "confluenti"), None); // ordem importa
        assert_eq!(fuzzy_score("", "qualquer"), Some(0));
        assert!(fuzzy_score("conf", "confluenti") < fuzzy_score("conf", "meu-conf"));
        assert!(fuzzy_score("api", "api") < fuzzy_score("api", "a-p-i"));
    }
}
