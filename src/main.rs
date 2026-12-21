mod config;
mod input;
mod options;
mod search;
mod theme;

use std::io::{self, IsTerminal};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Flex, Layout};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::{DefaultTerminal, Frame};

use config::Config;
use options::Options;
use search::Search;
use theme::Theme;

/// O que uma tela pede ao loop principal depois de uma tecla.
pub enum Action {
    None,
    Quit,
    /// Abrir o harness nesta pasta.
    Open(PathBuf),
    OpenOptions,
    /// Esc nas opções: volta para a busca.
    Cancel,
    /// Uma opção mudou: salva na hora.
    Changed(Config),
    /// Esc no primeiro uso: salva e começa a usar.
    Saved(Config),
}

struct App {
    /// Config salva em disco.
    config: Config,
    theme: Theme,
    /// Avisos do tema (cor inválida, tema não encontrado). Aparecem embaixo da busca.
    warnings: Vec<String>,
    search: Option<Search>,
    /// As opções, quando abertas, ocupam a tela no lugar da busca.
    options: Option<Options>,
    /// A pergunta "sair do devtator?" está aberta.
    confirm_quit: bool,
}

impl App {
    fn new(config: Config) -> Self {
        let (theme, warnings) = theme::for_config(&config);
        Self { config, theme, warnings, search: None, options: None, confirm_quit: false }
    }

    fn use_config(&mut self, cfg: Config) {
        let (theme, warnings) = theme::for_config(&cfg);
        self.theme = theme;
        self.warnings = warnings;
        self.config = cfg;
    }

    /// Abre a busca com a config atual, ou as opções se a pasta base não existir mais.
    fn start(&mut self) {
        match config::resolve_dir(&self.config.base_dir) {
            Some(base) => {
                match &mut self.search {
                    Some(search) => search.reload(&self.config, base),
                    None => self.search = Some(Search::new(base, &self.config)),
                }
                self.options = None;
            }
            None => {
                let note = format!("a pasta base ({}) não existe mais", self.config.base_dir);
                self.options = Some(Options::new(&self.config, true, Some(note)));
                self.search = None;
            }
        }
    }

    /// Grava no config.toml. O erro aparece nas opções.
    fn save(&mut self, cfg: Config) -> bool {
        match config::save(&cfg) {
            Ok(()) => {
                self.use_config(cfg);
                true
            }
            Err(e) => {
                if let Some(o) = &mut self.options {
                    o.fail(format!("não consegui salvar {}: {e}", config::path().display()));
                }
                false
            }
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<Option<PathBuf>> {
        loop {
            let (search, options) = (&mut self.search, &self.options);
            let (theme, config, warning) = (&self.theme, &self.config, self.warnings.first());
            let confirm = self.confirm_quit;
            terminal.draw(|f| {
                let t = options.as_ref().map_or(theme, |o| &o.theme);
                match (options, search) {
                    (Some(o), _) => o.draw(f),
                    (None, Some(s)) => s.draw(f, theme, config, warning.map(String::as_str)),
                    (None, None) => {
                        let area = f.area();
                        t.fill(f, area);
                    }
                }
                if confirm {
                    draw_confirm(f, t);
                }
            })?;

            let Event::Key(key) = event::read()? else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            // sair sempre pede confirmação, para Esc ou Ctrl+C sem querer não fecharem o devtator
            if self.confirm_quit {
                self.confirm_quit = false;
                if key.code == KeyCode::Esc || is_ctrl_c(&key) {
                    return Ok(None);
                }
                // outra tecla: fecha a pergunta e segue normal, sem perder o que foi digitado
            } else if is_ctrl_c(&key) {
                self.confirm_quit = true;
                continue;
            }

            let action = if let Some(o) = &mut self.options {
                o.key(key)
            } else if let Some(s) = &mut self.search {
                s.key(key, &self.config)
            } else {
                Action::Quit
            };

            match action {
                Action::None => {}
                Action::Quit => self.confirm_quit = true,
                Action::Open(dir) => return Ok(Some(dir)),
                Action::OpenOptions => self.options = Some(Options::new(&self.config, false, None)),
                Action::Cancel => self.start(),
                Action::Changed(cfg) => {
                    if self.save(cfg) {
                        if let Some(o) = &mut self.options {
                            o.saved();
                        }
                    }
                }
                Action::Saved(cfg) => {
                    if self.save(cfg) {
                        self.start();
                    }
                }
            }
        }
    }
}

fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
}

/// Pergunta "sair do devtator?" no meio da tela, por cima de qualquer tela.
fn draw_confirm(f: &mut Frame, t: &Theme) {
    let area = f.area();
    let [col] = Layout::horizontal([Constraint::Length(44.min(area.width))]).flex(Flex::Center).areas(area);
    let [rect] = Layout::vertical([Constraint::Length(3)]).flex(Flex::Center).areas(col);
    let block = t.panel(t.warn).style(t.base()).title_top(t.title(vec![t.bold("sair do devtator?")]));
    let keys = t.keys(&[("esc", "sai"), ("outra tecla", "continua")]).centered();
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(keys).block(block), rect);
}

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("devtator: {e}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--version") || has("-V") {
        println!("devtator {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("devtator precisa rodar num terminal"));
    }

    // --config: config com erro não impede abrir as opções (e ser regravada)
    let saved = if has("--config") { config::load().ok().flatten() } else { config::load()? };
    let mut app = App::new(saved.clone().unwrap_or_default());
    match saved {
        None => app.options = Some(Options::new(&app.config, true, None)),
        Some(_) => {
            app.start();
            if has("--config") && app.search.is_some() {
                app.options = Some(Options::new(&app.config, false, None));
            }
        }
    }

    let mut terminal = ratatui::init();
    let chosen = app.run(&mut terminal);
    ratatui::restore();
    let Some(dir) = chosen? else { return Ok(()) };
    let Some(search) = app.search else { return Ok(()) };

    // ponytail: recentes são conveniência, falha ao gravar não impede abrir o harness
    let _ = config::save_recent(&search.recents, &dir, app.config.max_recents);
    // exec troca este processo pelo harness: quando ele fecha, sobra só o shell
    let err = Command::new("sh")
        .arg("-c")
        .arg(&app.config.harness)
        .current_dir(&dir)
        .env("PWD", &dir)
        .exec();
    Err(io::Error::new(err.kind(), format!("falha ao abrir o harness: {err}")))
}
