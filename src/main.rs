mod config;
mod input;
mod options;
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
use options::Options;
use search::Search;
use setup::Setup;
use theme::Theme;

/// O que uma tela pede ao loop principal depois de uma tecla.
pub enum Action {
    None,
    Quit,
    /// Abrir o harness nesta pasta.
    Open(PathBuf),
    OpenOptions,
    /// Esc no assistente (primeiro passo) ou no menu de opções.
    Cancel,
    Saved(Config),
}

/// O assistente e o menu de opções, quando abertos, ficam por cima da busca.
struct App {
    /// Config salva. O menu de opções edita uma cópia até salvar.
    config: Config,
    theme: Theme,
    /// Avisos do tema (cor inválida, tema não encontrado). Aparecem na borda da busca.
    warnings: Vec<String>,
    search: Option<Search>,
    setup: Option<Setup>,
    options: Option<Options>,
}

impl App {
    fn new(config: Config) -> Self {
        let (theme, warnings) = theme::for_config(&config);
        Self { config, theme, warnings, search: None, setup: None, options: None }
    }

    /// Usa esta config: tema, busca e, se a pasta base sumiu, o assistente.
    fn apply(&mut self, cfg: Config) {
        let (theme, warnings) = theme::for_config(&cfg);
        self.theme = theme;
        self.warnings = warnings;
        match config::resolve_dir(&cfg.base_dir) {
            Some(base) => {
                match &mut self.search {
                    Some(search) => search.reload(&cfg, base),
                    None => self.search = Some(Search::new(base, &cfg)),
                }
                self.setup = None;
            }
            None => {
                let note = format!("a pasta base configurada ({}) não existe mais", cfg.base_dir);
                self.setup = Some(Setup::new(Some(&cfg), Some(note)));
                self.search = None;
            }
        }
        self.options = None;
        self.config = cfg;
    }

    /// Recarrega a busca com esta config, se a pasta base dela existir.
    fn reload_search(&mut self, cfg: &Config) {
        if let (Some(search), Some(base)) = (&mut self.search, config::resolve_dir(&cfg.base_dir)) {
            search.reload(cfg, base);
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<Option<PathBuf>> {
        loop {
            let (setup, search, options) = (&self.setup, &mut self.search, &self.options);
            let (theme, config, warning) = (&self.theme, &self.config, self.warnings.first());
            terminal.draw(|f| {
                if let Some(setup) = setup {
                    return setup.draw(f);
                }
                if let Some(search) = search {
                    // com o menu aberto, a busca atrás já usa as opções em edição
                    let (t, c) = match options {
                        Some(o) => (&o.theme, &o.cfg),
                        None => (theme, config),
                    };
                    search.draw(f, t, c, warning.map(String::as_str));
                    if let Some(o) = options {
                        o.draw(f);
                    }
                }
            })?;

            let Event::Key(key) = event::read()? else { continue };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                return Ok(None);
            }
            let action = if let Some(setup) = &mut self.setup {
                setup.key(key)
            } else if let Some(options) = &mut self.options {
                options.key(key)
            } else if let Some(search) = &mut self.search {
                search.key(key, &self.config)
            } else {
                Action::Quit
            };

            // opções aplicadas na hora: a lista atrás acompanha
            if let Some(o) = &mut self.options {
                if o.dirty {
                    o.dirty = false;
                    let cfg = o.cfg.clone();
                    self.reload_search(&cfg);
                }
            }

            match action {
                Action::None => {}
                Action::Quit => return Ok(None),
                Action::Open(dir) => return Ok(Some(dir)),
                Action::OpenOptions => self.options = Some(Options::new(&self.config)),
                Action::Cancel if self.options.is_some() => {
                    self.options = None; // desfaz: volta para a config salva
                    let cfg = self.config.clone();
                    self.reload_search(&cfg);
                }
                Action::Cancel if self.search.is_some() => self.setup = None,
                Action::Cancel => return Ok(None),
                Action::Saved(cfg) => match config::save(&cfg) {
                    Ok(()) => self.apply(cfg),
                    Err(e) => {
                        let msg = format!("✗ não consegui salvar {}: {e}", config::path().display());
                        match (&mut self.options, &mut self.setup) {
                            (Some(o), _) => o.fail(msg),
                            (None, Some(s)) => s.fail(msg),
                            (None, None) => {}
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

    let mut app;
    if has("--config") {
        // config com erro não impede refazer a configuração
        let prev = config::load().ok().flatten();
        app = App::new(prev.clone().unwrap_or_default());
        app.setup = Some(Setup::new(prev.as_ref(), None));
    } else {
        match config::load()? {
            Some(cfg) => {
                app = App::new(cfg.clone());
                app.apply(cfg);
            }
            None => {
                app = App::new(Config::default());
                app.setup = Some(Setup::new(None, None));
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
