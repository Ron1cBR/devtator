//! Arquivos do devtator (config e recentes) e consultas ao sistema de arquivos.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme;

pub const DEFAULT_BASE: &str = "/var/www";
pub const MAX_RECENTS: u32 = 50;

/// Harness prontos. Todos sem pedir permissão, no padrão dos aliases xclaude, xcodex e xkiro.
pub const HARNESSES: [(&str, &str); 3] = [
    ("Claude Code", "claude --dangerously-skip-permissions"),
    ("Codex", "codex --yolo"),
    ("Kiro", "kiro-cli chat --trust-all-tools"),
];

/// Opção que faltar no arquivo usa o valor de `Default`, então configs antigas continuam valendo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub base_dir: String,
    pub harness: String,
    pub max_recents: u32,
    pub show_hidden: bool,
    pub theme: String,
    pub theme_background: bool,
    pub rounded_corners: bool,
    pub show_preview: bool,
    pub show_git_branch: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_dir: DEFAULT_BASE.to_string(),
            harness: HARNESSES[0].1.to_string(),
            max_recents: 20,
            show_hidden: false,
            theme: theme::DEFAULT.to_string(),
            theme_background: true,
            rounded_corners: true,
            show_preview: true,
            show_git_branch: true,
        }
    }
}

pub struct OptionInfo {
    pub key: &'static str,
    /// Índice em `TABS`.
    pub tab: usize,
    pub desc: &'static str,
}

pub const TABS: [&str; 2] = ["geral", "visual"];

/// Cada opção do `Config`, com a aba do menu F2 e a descrição.
/// A descrição é um texto só: vira o comentário do arquivo e o texto do menu.
pub static OPTIONS: [OptionInfo; 9] = [
    OptionInfo {
        key: "base_dir",
        tab: 0,
        desc: "Pasta onde a busca começa.\nO ← sobe além dela, até a raiz /.",
    },
    OptionInfo {
        key: "harness",
        tab: 0,
        desc: "Comando que abre o harness na pasta escolhida.\nRoda com sh -c, então aliases do shell não funcionam aqui.",
    },
    OptionInfo {
        key: "max_recents",
        tab: 0,
        desc: "Quantas pastas abertas lembrar. Elas aparecem no topo, com ★.\nDe 0 a 50. 0 desliga.",
    },
    OptionInfo {
        key: "show_hidden",
        tab: 0,
        desc: "Mostrar as pastas que começam com . (ocultas).",
    },
    OptionInfo {
        key: "theme",
        tab: 1,
        desc: "Tema das cores.\nCrie o seu copiando um tema de /usr/share/devtator/themes para ~/.config/devtator/themes.",
    },
    OptionInfo {
        key: "theme_background",
        tab: 1,
        desc: "Pintar o fundo com a cor do tema.\nDesligado usa o fundo do terminal. Tema claro em terminal escuro fica ilegível.",
    },
    OptionInfo {
        key: "rounded_corners",
        tab: 1,
        desc: "Cantos arredondados nas caixas (╭╮). Desligado usa cantos retos (┌┐).",
    },
    OptionInfo {
        key: "show_preview",
        tab: 1,
        desc: "Mostrar a caixa de prévia ao lado da lista.\nEla só aparece com o terminal de 80 colunas ou mais.",
    },
    OptionInfo {
        key: "show_git_branch",
        tab: 1,
        desc: "Mostrar a branch do git na lista e na prévia.\nLê o .git/HEAD de cada pasta, sem rodar o git.",
    },
];

const HEADER: &str = "#? Configuração do devtator. Edite à mão ou pelo menu F2.\n\
                      #? Opção que faltar usa o valor padrão.\n";

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// Pasta de configuração do devtator.
pub fn dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => home().join(".config"),
    }
    .join("devtator")
}

pub fn path() -> PathBuf {
    dir().join("config.toml")
}

fn recents_path() -> PathBuf {
    dir().join("recentes.txt")
}

pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// Caminho com `~` no lugar da pasta pessoal, para exibir.
pub fn display(path: &Path) -> String {
    let home = home();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Pasta existente, já resolvida (sem `~`, sem `..`, sem barra final).
pub fn resolve_dir(path: &str) -> Option<PathBuf> {
    fs::canonicalize(expand_home(path.trim())).ok().filter(|p| p.is_dir())
}

/// Arquivo ausente ou vazio = None (primeiro uso).
/// Arquivo inválido = erro, para nunca sobrescrever o que você editou à mão.
pub fn load() -> io::Result<Option<Config>> {
    let path = path();
    match fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Texto do `config.toml`: cada opção com a descrição dela em comentário, como o `btop.conf`.
pub fn render(config: &Config) -> Result<String, toml::ser::Error> {
    let table = toml::Table::try_from(config)?;
    let mut out = HEADER.to_string();
    for opt in &OPTIONS {
        out.push('\n');
        for line in opt.desc.lines() {
            out.push_str(&format!("#* {line}\n"));
        }
        if let Some(value) = table.get(opt.key) {
            out.push_str(&format!("{} = {value}\n", opt.key));
        }
    }
    Ok(out)
}

pub fn save(config: &Config) -> io::Result<()> {
    let text = render(config).map_err(io::Error::other)?;
    fs::create_dir_all(dir())?;
    // grava num temporário e troca: o config.toml nunca fica pela metade
    let tmp = dir().join("config.toml.tmp");
    fs::write(&tmp, text)?;
    fs::rename(tmp, path())
}

pub fn load_recents(max: u32) -> Vec<PathBuf> {
    let mut recents: Vec<PathBuf> = fs::read_to_string(recents_path())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    recents.truncate(max.min(MAX_RECENTS) as usize);
    recents
}

pub fn save_recent(recents: &[PathBuf], opened: &Path, max: u32) -> io::Result<()> {
    if max == 0 {
        return Ok(()); // recentes desligados
    }
    let mut list = vec![opened.to_path_buf()];
    list.extend(recents.iter().filter(|r| *r != opened).cloned());
    list.truncate(max.min(MAX_RECENTS) as usize);
    let text: String = list.iter().map(|r| format!("{}\n", r.display())).collect();
    fs::create_dir_all(dir())?;
    fs::write(recents_path(), text)
}

/// Subpastas em ordem alfabética sem diferenciar maiúsculas.
/// `hidden` = incluir as que começam com `.`.
pub fn list_subdirs(dir: &Path, hidden: bool) -> Vec<String> {
    // ponytail: nomes que não são UTF-8 ficam de fora
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| hidden || !n.starts_with('.'))
        .collect();
    names.sort_by_cached_key(|n| n.to_lowercase());
    names
}

/// Branch atual lida de `.git/HEAD`, sem rodar o git.
pub fn git_branch(dir: &Path) -> Option<String> {
    // ponytail: submódulos e worktrees (.git é arquivo) ficam sem branch
    let head = fs::read_to_string(dir.join(".git/HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_string()),
        None => head.get(..7).map(str::to_string), // HEAD solto: hash curto
    }
}

/// Programa que o comando roda (ignora variáveis como `FOO=1` no começo).
pub fn program(cmd: &str) -> Option<&str> {
    cmd.split_whitespace().find(|t| !t.contains('='))
}

/// O programa do comando existe e é executável (caminho direto ou no PATH)?
pub fn is_installed(cmd: &str) -> bool {
    let Some(prog) = program(cmd) else { return false };
    let executable = |p: &Path| {
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if prog.contains('/') {
        return executable(&expand_home(prog));
    }
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| executable(&d.join(prog))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programa_do_comando() {
        assert_eq!(program("claude --dangerously-skip-permissions"), Some("claude"));
        assert_eq!(program("FOO=1 codex"), Some("codex"));
        assert_eq!(program("   "), None);
        assert!(is_installed("sh -c true"));
        assert!(!is_installed("nao-existe-devtator-xyz"));
    }

    #[test]
    fn config_antiga_continua_valendo() {
        let old: Config = toml::from_str("base_dir = \"/srv\"\nharness = \"codex --yolo\"\n").unwrap();
        assert_eq!(old.base_dir, "/srv");
        assert_eq!(old.harness, "codex --yolo");
        assert_eq!(old.theme, theme::DEFAULT); // o resto vem do padrão
        assert_eq!(old.max_recents, 20);
        assert!(old.theme_background && old.show_preview);
        assert!(toml::from_str::<Config>("max_recents = \"muitos\"").is_err());
    }

    #[test]
    fn grava_comentado_e_le_de_volta() {
        let c = Config {
            base_dir: "/tmp/com \"aspas\" e espaço".into(),
            show_hidden: true,
            max_recents: 7,
            ..Config::default()
        };
        let text = render(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
        for opt in &OPTIONS {
            assert!(text.contains(&format!("\n{} = ", opt.key)), "{} sem valor", opt.key);
            let first = opt.desc.lines().next().unwrap();
            assert!(text.contains(&format!("#* {first}\n")), "{} sem comentário", opt.key);
        }
        // toda opção do Config está na tabela OPTIONS (e vice-versa)
        assert_eq!(toml::Table::try_from(&c).unwrap().len(), OPTIONS.len());
    }
}
