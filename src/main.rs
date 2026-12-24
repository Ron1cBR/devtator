mod clipboard;
mod config;
mod diff;
mod diff_path;
mod filter;
mod input;
mod letters;
mod menu;
mod options;
mod panes;
mod projects;
mod search;
mod session;
mod shell_menu;
mod start;
mod syntax;
mod sys;
mod talks;
mod term;
mod theme;
mod usage;
mod words;

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};

use config::Config;
use menu::{Answer, Menu};
use search::{Search, harness_name};
use start::Start;
use theme::Theme;

/// Ritmo do cursor que pisca.
pub const BLINK: Duration = Duration::from_millis(550);

/// O que o terminal avisa do mouse: nada, só cliques e a roda, ou também os movimentos.
const MOUSE_OFF: &str = "\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l";
const MOUSE_CLICKS: &str = "\x1b[?1000h\x1b[?1006h";
const MOUSE_ALL: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h";

/// Desliga tudo o que uma tela, a sessão ou um programa dela pode ter ligado no terminal: quadro pela
/// metade, mouse, foco, colagem, teclado e cursor. É para quando o devtator quebra e não dá tempo de
/// desfazer cada coisa. Desligar o que já está desligado não faz nada.
const RESET: &str = "\x1b[?2026l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1l\x1b[?12l\x1b[?1004l\x1b[?2004l\x1b[?2031l\
                     \x1b[=0u\x1b[<16u\x1b[>4m\x1b>\x1b[0 q\x1b[0m\x1b[?25h";

/// O que uma tela pede ao loop principal depois de uma tecla.
pub enum Action {
    None,
    /// Abrir o harness nesta pasta, com este comando.
    Open(PathBuf, String),
    Menu,
    /// Fim da primeira vez: salva e começa a usar.
    Saved(Config),
}

enum Screen {
    Start(Start),
    Search(Search),
}

pub struct App {
    /// Config salva em disco.
    config: Config,
    theme: Theme,
    /// Avisos do tema (cor inválida, tema não encontrado). Aparecem embaixo da busca.
    warnings: Vec<String>,
    screen: Screen,
    /// O menu, quando aberto, fica por cima da tela apagada.
    menu: Option<Menu>,
}

/// A busca com a config atual, ou a primeira vez se a pasta base não existir.
fn screen_for(config: &Config) -> Screen {
    match config::resolve_dir(&config.base_dir) {
        Some(base) => Screen::Search(Search::new(base, &config.harness)),
        None => Screen::Start(Start::new(config, false)),
    }
}

impl App {
    fn new(saved: Option<Config>) -> Self {
        let config = saved.clone().unwrap_or_default();
        let (theme, warnings) = theme::for_config(&config);
        let screen = match saved {
            Some(_) => screen_for(&config),
            None => Screen::Start(Start::new(&config, true)),
        };
        Self { config, theme, warnings, screen, menu: None }
    }

    /// Grava no config.toml e já aplica.
    fn save(&mut self, cfg: Config) -> Result<(), String> {
        config::save(&cfg).map_err(|e| format!("não consegui salvar {}: {e}", config::path().display()))?;
        (self.theme, self.warnings) = theme::for_config(&cfg);
        self.config = cfg;
        Ok(())
    }

    /// Nome curto de uma pasta: a partir da pasta base, ou o caminho inteiro se estiver fora dela.
    fn label(&self, dir: &Path) -> String {
        let base = config::resolve_dir(&self.config.base_dir);
        match base.and_then(|b| dir.strip_prefix(b).ok().map(config::text)) {
            Some(path) if !path.is_empty() => path,
            _ => config::display(dir),
        }
    }

    /// Fecha o menu e aplica na tela as opções que mudaram.
    fn close_menu(&mut self) {
        self.menu = None;
        match (&mut self.screen, config::resolve_dir(&self.config.base_dir)) {
            (Screen::Search(search), Some(base)) => search.reload(base, &self.config.harness),
            (Screen::Search(_), None) => self.screen = screen_for(&self.config),
            (Screen::Start(_), _) => {}
        }
    }

    fn draw(&mut self, terminal: &mut DefaultTerminal, eye: bool) -> io::Result<()> {
        let (t, menu) = (&self.theme, &self.menu);
        terminal.draw(|f| {
            let area = f.area();
            t.fill(f, area);
            let buf = f.buffer_mut();
            let behind = menu.is_some();
            match &mut self.screen {
                Screen::Start(s) => s.draw(buf, t, eye, behind),
                Screen::Search(s) => {
                    s.draw(buf, t, &self.config, self.warnings.first().map(String::as_str), eye);
                }
            }
            if let Some(menu) = menu {
                t.dim(buf);
                menu.draw(f, t, &harness_name(&self.config.harness), eye);
            }
        })?;
        Ok(())
    }

    /// Devolve a pasta escolhida e o comando, ou None se for para sair.
    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<Option<(PathBuf, String)>> {
        let mut eye = true;
        let mut mouse = MOUSE_OFF;
        loop {
            // a busca só quer cliques e a roda: receber cada movimento do mouse seria trabalho à toa
            let wanted = match (&self.menu, &self.screen) {
                (Some(_), _) => MOUSE_ALL,
                (None, Screen::Search(_)) => MOUSE_CLICKS,
                (None, Screen::Start(_)) => MOUSE_OFF,
            };
            if mouse != wanted {
                mouse = wanted;
                send(MOUSE_OFF);
                send(mouse);
                sys::keyboard(if mouse == MOUSE_OFF { sys::Keyboard::Keys } else { sys::Keyboard::Mouse });
            }
            self.draw(terminal, eye)?;
            if !event::poll(BLINK)? {
                eye = !eye;
                continue;
            }
            let event = sys::read_event()?;
            eye = true;
            if let Event::Resize(..) = event {
                // tela limpa mesmo que o tamanho seja igual: ir e voltar depressa apaga o que estava
                // nela, e o ratatui só compara com o último tamanho que viu
                let area = terminal.size()?.into();
                terminal.resize(area)?;
                continue;
            }
            if let Some(menu) = &mut self.menu {
                let answer = match event {
                    Event::Key(key) if key.kind == KeyEventKind::Press => menu.key(key, &self.config),
                    Event::Mouse(ev) => menu.mouse(ev, terminal.get_frame().area(), &self.config),
                    _ => continue,
                };
                match answer {
                    Answer::None => {}
                    Answer::Back => self.close_menu(),
                    Answer::Quit => return Ok(None),
                    Answer::Changed(cfg) => {
                        let result = self.save(cfg);
                        if let Some(menu) = &mut self.menu {
                            menu.saved(result);
                        }
                    }
                }
                continue;
            }
            let action = match (event, &mut self.screen) {
                (Event::Key(key), _) if key.kind != KeyEventKind::Press => continue,
                (Event::Key(key), _) if is_ctrl_c(&key) => {
                    self.menu = Some(Menu::quit());
                    continue;
                }
                (Event::Key(key), Screen::Start(s)) => s.key(key),
                (Event::Key(key), Screen::Search(s)) => s.key(key, &self.config),
                (Event::Mouse(ev), Screen::Search(s)) => s.mouse(ev, &self.config),
                _ => continue,
            };
            match action {
                Action::None => {}
                Action::Open(dir, cmd) => return Ok(Some((dir, cmd))),
                Action::Menu => self.menu = Some(Menu::new()),
                Action::Saved(cfg) => match (self.save(cfg), &mut self.screen) {
                    (Err(e), Screen::Start(s)) => s.fail(e),
                    _ => self.screen = screen_for(&self.config),
                },
            }
        }
    }
}

fn is_ctrl_c(key: &KeyEvent) -> bool {
    key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
}

fn main() -> ExitCode {
    match real_main() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("devtator: {e}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> io::Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--version") || has("-V") {
        println!("devtator {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    if has(usage::FLAG) {
        return usage::print().map(|()| ExitCode::SUCCESS);
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("devtator precisa rodar num terminal"));
    }
    sys::prepare()?;

    // --config: config com erro não impede abrir as opções (e ser regravada)
    let saved = if has("--config") { config::load().ok().flatten() } else { config::load()? };
    let mut app = App::new(saved);
    if has("--config") && matches!(app.screen, Screen::Search(_)) {
        app.menu = Some(Menu::options(&app.config));
    }

    // guarda o título da janela, para devolver ao sair
    send(&format!("{}\x1b]2;devtator\x07", session::TITLE_SAVE));
    let result = open(&mut app);
    send(session::TITLE_BACK);
    sys::restore();
    result
}

/// Manda uma sequência direto para o terminal.
fn send(sequence: &str) {
    let mut out = io::stdout();
    let _ = out.write_all(sequence.as_bytes()).and_then(|()| out.flush());
}

fn open(app: &mut App) -> io::Result<ExitCode> {
    let mut terminal = ratatui::init();
    // se algo quebrar, o terminal volta para o shell como estava. Na thread do diff não: a sessão continua
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() != Some(diff::THREAD) {
            send(RESET); // antes de sair da tela: alguns terminais guardam o teclado de cada uma
            restore(info);
            send(session::TITLE_BACK);
            sys::restore();
            // sair já: o resto de um quadro ainda na fila sujaria o shell
            std::process::exit(101);
        }
    }));
    let chosen = app.run(&mut terminal);
    sys::mute_if_closed();
    sys::wait_release();
    send(MOUSE_OFF);
    ratatui::restore();
    match chosen? {
        Some((dir, cmd)) => session::run(app, &dir, &cmd).map(ExitCode::from),
        None => Ok(ExitCode::SUCCESS),
    }
}
