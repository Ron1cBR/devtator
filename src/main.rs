mod config;
mod search;
mod setup;
mod theme;

use std::io::{self, IsTerminal};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

use config::Config;
use search::Search;
use setup::Setup;

/// O que uma tela pede ao loop principal depois de uma tecla.
pub enum Action {
    None,
    Quit,
    /// Abrir o harness nesta pasta.
    Open(PathBuf),
    OpenSetup,
    /// Esc no primeiro passo da configuração.
    Cancel,
    Saved(Config),
}

/// A configuração, quando aberta, fica por cima da busca.
struct App {
    config: Option<Config>,
    search: Option<Search>,
    setup: Option<Setup>,
}

impl App {
    /// Abre a busca com esta config, ou a configuração se a pasta base não existir mais.
    fn start(&mut self, config: Config) {
        match config::resolve_dir(&config.base_dir) {
            Some(base) => {
                self.search = Some(Search::new(base, config.harness.clone()));
                self.setup = None;
            }
            None => {
                let note = format!("a pasta base configurada ({}) não existe mais", config.base_dir);
                self.setup = Some(Setup::new(Some(&config), Some(note)));
                self.search = None;
            }
        }
        self.config = Some(config);
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<Option<PathBuf>> {
        loop {
            terminal.draw(|f| match (&self.setup, &mut self.search) {
                (Some(setup), _) => setup.draw(f),
                (None, Some(search)) => search.draw(f),
                (None, None) => {}
            })?;
            let Event::Key(key) = event::read()? else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(None);
            }
            let action = match (&mut self.setup, &mut self.search) {
                (Some(setup), _) => setup.key(key),
                (None, Some(search)) => search.key(key),
                (None, None) => Action::Quit,
            };
            match action {
                Action::None => {}
                Action::Quit => return Ok(None),
                Action::Open(dir) => return Ok(Some(dir)),
                Action::OpenSetup => self.setup = Some(Setup::new(self.config.as_ref(), None)),
                Action::Cancel if self.search.is_some() => self.setup = None,
                Action::Cancel => return Ok(None),
                Action::Saved(config) => match config::save(&config) {
                    Ok(()) => self.start(config),
                    Err(e) => {
                        if let Some(setup) = &mut self.setup {
                            setup.fail(format!("não consegui salvar {}: {e}", config::path().display()));
                        }
                    }
                },
            }
        }
    }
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

    let mut app = App { config: None, search: None, setup: None };
    if has("--config") {
        // config com erro não impede refazer a configuração
        let prev = config::load().ok().flatten();
        app.setup = Some(Setup::new(prev.as_ref(), None));
        app.config = prev;
    } else {
        match config::load()? {
            Some(config) => app.start(config),
            None => app.setup = Some(Setup::new(None, None)),
        }
    }

    let mut terminal = ratatui::init();
    let chosen = app.run(&mut terminal);
    ratatui::restore();
    let Some(dir) = chosen? else { return Ok(()) };
    let Some(search) = app.search else { return Ok(()) };

    // ponytail: recentes são conveniência, falha ao gravar não impede abrir o harness
    let _ = config::save_recent(&search.recents, &dir);
    // exec troca este processo pelo harness: quando ele fecha, sobra só o shell
    let err = Command::new("sh")
        .arg("-c")
        .arg(&search.harness)
        .current_dir(&dir)
        .env("PWD", &dir)
        .exec();
    Err(io::Error::new(err.kind(), format!("falha ao abrir o harness: {err}")))
}
