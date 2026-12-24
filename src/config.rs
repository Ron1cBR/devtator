//! Arquivo de configuração do devtator e consultas ao sistema de arquivos.

use std::fs;
use std::io;
use std::path::{Path, PathBuf, is_separator};

use serde::{Deserialize, Serialize};

use crate::{sys, theme};

pub const DEFAULT_BASE: &str = if cfg!(windows) { "~" } else { "/var/www" };

/// Até quantos níveis abaixo da pasta atual a busca olha.
const SEARCH_DEPTH: usize = 3;
/// Teto de pastas lidas numa busca, para não travar em lugares enormes.
const SEARCH_MAX_READS: usize = 1000;
/// Pastas de dependências e de build: a busca não entra nelas.
const SEARCH_IGNORED: [&str; 3] = ["node_modules", "vendor", "target"];

/// Harness prontos: o nome, o comando que pede permissão e o que faz tudo sem pedir.
pub const HARNESSES: [(&str, &str, &str); 3] = [
    ("Claude Code", "claude", "claude --dangerously-skip-permissions"),
    ("Codex", "codex", "codex --yolo"),
    ("Kiro", "kiro-cli chat", "kiro-cli chat --trust-all-tools"),
];

/// Qual dos prontos é este comando, e se ele abre sem pedir permissão. None se for um comando seu.
pub fn preset(cmd: &str) -> Option<(usize, bool)> {
    HARNESSES.iter().position(|(_, ask, free)| cmd == *ask || cmd == *free).map(|i| (i, cmd == HARNESSES[i].2))
}

fn command(i: usize, free: bool) -> String {
    let (_, ask, all) = HARNESSES[i];
    if free { all } else { ask }.to_string()
}

/// O vizinho na lista, com a mesma escolha de permissão. Comando seu: → vai para o primeiro, ← para o último.
pub fn next_harness(cmd: &str, delta: i64) -> String {
    let (i, free) = match preset(cmd) {
        Some((i, free)) => (i as i64, free),
        None => (if delta > 0 { -1 } else { 0 }, false),
    };
    command((i + delta).rem_euclid(HARNESSES.len() as i64) as usize, free)
}

/// O mesmo harness com a outra escolha de permissão. None se for um comando seu.
pub fn switch_permission(cmd: &str) -> Option<String> {
    preset(cmd).map(|(i, free)| command(i, !free))
}

/// Opção que faltar no arquivo usa o valor de `Default`, então configs antigas continuam valendo.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub base_dir: String,
    pub harness: String,
    pub theme: String,
    pub theme_background: bool,
    pub rounded_corners: bool,
    pub diff_side_by_side: bool,
    pub diff_exact: bool,
    pub diff_colors: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_dir: DEFAULT_BASE.to_string(),
            harness: HARNESSES[0].1.to_string(),
            theme: theme::DEFAULT.to_string(),
            theme_background: true,
            rounded_corners: true,
            diff_side_by_side: false,
            diff_exact: true,
            diff_colors: true,
        }
    }
}

pub struct OptionInfo {
    pub key: &'static str,
    pub desc: &'static str,
}

/// Cada opção do `Config` com a descrição dela.
/// A descrição é um texto só: vira o comentário do arquivo e a ajuda da tela de opções.
/// A primeira linha é a explicação, as outras são detalhes.
pub static OPTIONS: [OptionInfo; 8] = [
    OptionInfo {
        key: "base_dir",
        desc: if cfg!(windows) {
            "Pasta onde a busca começa.\nO ← sobe além dela, até a raiz do disco."
        } else {
            "Pasta onde a busca começa.\nO ← sobe além dela, até a raiz /."
        },
    },
    OptionInfo {
        key: "harness",
        desc: if cfg!(windows) {
            "Comando que abre o harness na pasta escolhida.\nRoda sem o PowerShell, então aliases dele não funcionam aqui."
        } else {
            "Comando que abre o harness na pasta escolhida.\nRoda com sh -c, então aliases do shell não funcionam aqui."
        },
    },
    OptionInfo {
        key: "theme",
        desc: "Cores da interface. ←→ troca e já aplica.\nTemas seus: ~/.config/devtator/themes/",
    },
    OptionInfo {
        key: "theme_background",
        desc: "Fundo pintado com a cor do tema, ou o fundo do seu terminal.\nTema claro com o fundo de um terminal escuro fica ilegível.",
    },
    OptionInfo { key: "rounded_corners", desc: "Cantos da caixa: arredondados (╭╮) ou retos (┌┐)." },
    OptionInfo {
        key: "diff_side_by_side",
        desc: "Antigo em cima e novo embaixo, ou um ao lado do outro.\nLado a lado precisa de 70 colunas.",
    },
    OptionInfo { key: "diff_exact", desc: "Deixa mais forte o pedaço exato que mudou na linha." },
    OptionInfo {
        key: "diff_colors",
        desc: "Pinta o código do diff conforme a linguagem.\nGo, PHP, Rust, YAML, Python, Dart, JSON, TypeScript, JavaScript, CSS, SCSS, HTML e Vue.",
    },
];

/// Descrição de uma opção do `Config`.
pub fn desc(key: &str) -> &'static str {
    OPTIONS.iter().find(|o| o.key == key).map_or("", |o| o.desc)
}

const HEADER: &str = "#? Configuração do devtator. Edite à mão ou no menu, em options.\n\
                      #? Opção que faltar usa o valor padrão.\n";

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default())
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

pub fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix('~').and_then(|rest| rest.strip_prefix(is_separator)) {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// Caminho com `~` no lugar da pasta pessoal, para exibir.
pub fn display(path: &Path) -> String {
    let home = home();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", text(rest)),
        _ => text(path),
    }
}

/// O caminho como aparece nas telas e no `config.toml`: com `/`, também no Windows.
pub fn text(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) { text.replace('\\', "/") } else { text.into_owned() }
}

/// Pasta existente, já resolvida (sem `~`, sem `..`, sem barra final).
pub fn resolve_dir(path: &str) -> Option<PathBuf> {
    let path = path.trim();
    // o "Copiar como caminho" do Explorer põe aspas, que nenhum nome pode ter no Windows
    let path = if cfg!(windows) { path.trim_matches('"') } else { path };
    sys::resolve(&expand_home(path)).ok().filter(|p| p.is_dir())
}

/// O nome começa com `start`? No Windows, com qualquer maiúscula.
pub fn begins(name: &str, start: &str) -> bool {
    match cfg!(windows) {
        true => name.get(..start.len()).is_some_and(|name| name.eq_ignore_ascii_case(start)),
        false => name.starts_with(start),
    }
}

/// Arquivo ausente ou vazio = None (primeiro uso).
/// Arquivo inválido = erro, para nunca sobrescrever o que você editou à mão.
pub fn load() -> io::Result<Option<Config>> {
    let path = path();
    let invalid = |e: &dyn std::fmt::Display, hint: &str| {
        io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}{hint}", path.display()))
    };
    match fs::read_to_string(&path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => toml::from_str(&text).map(Some).map_err(|e| {
            let slashes = cfg!(windows) && text.contains('\\');
            invalid(&e, if slashes { "Escreva os caminhos com /, como em C:/Users/voce" } else { "" })
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(invalid(&"salve o arquivo em UTF-8", "")),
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
    write(&path(), &render(config).map_err(io::Error::other)?)
}

/// Grava num temporário e troca: o arquivo nunca fica pela metade. Cada janela usa o seu temporário.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new("/")))?;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, text)?;
    fs::rename(tmp, path)
}

/// Subpastas em ordem alfabética sem diferenciar maiúsculas. As ocultas (começam com `.`, ou têm o
/// atributo no Windows) vêm no fim.
pub fn list_subdirs(dir: &Path) -> Vec<String> {
    // ponytail: nomes que não são UTF-8 ficam de fora
    let mut names: Vec<(bool, String)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| match e.file_type() {
            Ok(t) if t.is_symlink() => e.path().is_dir(), // só o link precisa de outra consulta ao disco
            Ok(t) => t.is_dir(),
            Err(_) => false,
        })
        .filter_map(|e| Some((sys::hidden(&e)?, e.file_name().into_string().ok()?)))
        .collect();
    names.sort_by_cached_key(|(hidden, n)| (*hidden || n.starts_with('.'), n.to_lowercase()));
    names.into_iter().map(|(_, name)| name).collect()
}

/// Pasta com `.git` (pasta, ou arquivo nos worktrees).
pub fn is_project(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// Subpastas de `root` em até `SEARCH_DEPTH` níveis, com o caminho a partir de `root`.
/// As mais rasas vêm primeiro. Não entra em projetos, então o que há dentro deles não aparece.
/// Se `root` já está dentro de um projeto, devolve só as subpastas diretas.
pub fn find_subdirs(root: &Path) -> Vec<String> {
    let mut found = list_subdirs(root);
    if root.ancestors().any(is_project) {
        return found;
    }
    let (mut start, mut reads) = (0, 1);
    for _ in 1..SEARCH_DEPTH {
        let end = found.len();
        for i in start..end {
            let parent = found[i].clone();
            let path = root.join(&parent);
            if SEARCH_IGNORED.contains(&parent.as_str()) || path.is_symlink() || is_project(&path) {
                continue;
            }
            if reads == SEARCH_MAX_READS {
                return found;
            }
            reads += 1;
            let names = list_subdirs(&path).into_iter().filter(|n| !SEARCH_IGNORED.contains(&n.as_str()));
            found.extend(names.map(|n| format!("{parent}/{n}")));
        }
        start = end;
    }
    found
}

/// Branch atual lida do `HEAD`, sem rodar o git.
pub fn git_branch(dir: &Path) -> Option<String> {
    let git = dir.join(".git");
    let head = fs::read_to_string(git.join("HEAD")).or_else(|_| {
        // worktree: `.git` é um arquivo que aponta para a pasta de verdade
        let text = fs::read_to_string(&git)?;
        let real = text.trim().strip_prefix("gitdir: ").unwrap_or_default();
        fs::read_to_string(dir.join(real).join("HEAD"))
    });
    let head = head.ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => Some(branch.to_string()),
        None => head.get(..7).map(str::to_string), // HEAD solto: hash curto
    }
}

/// Programa que o comando roda (ignora variáveis como `FOO=1` no começo, que o Windows não aceita). Entre
/// aspas ele pode ter espaços, como em `"C:/Program Files/..."`.
pub fn program(cmd: &str) -> Option<&str> {
    match cmd.trim_start().strip_prefix('"') {
        Some(rest) => rest.split('"').next().filter(|p| !p.is_empty()),
        None => cmd.split_whitespace().find(|t| cfg!(windows) || !t.contains('=')),
    }
}

/// O nome do programa, sem a pasta. No Windows, também sem o `.exe` ou o `.cmd`.
pub fn program_name(prog: &str) -> &str {
    let path = Path::new(prog);
    let name = if cfg!(windows) { path.file_stem() } else { path.file_name() };
    name.and_then(|n| n.to_str()).unwrap_or(prog)
}

/// Onde está o programa: o caminho direto, ou a primeira pasta do PATH que tem ele.
pub fn find(prog: &str) -> Option<PathBuf> {
    if prog.contains(is_separator) {
        return sys::executable(&expand_home(prog));
    }
    let paths = std::env::var_os("PATH")?;
    // no Windows é este caminho que abre, e uma pasta relativa acharia um de mesmo nome dentro do projeto
    let trusted = |dir: &PathBuf| cfg!(unix) || dir.is_absolute();
    std::env::split_paths(&paths).filter(trusted).find_map(|dir| sys::executable(&dir.join(prog)))
}

/// O programa do comando existe e é executável (caminho direto ou no PATH)?
pub fn is_installed(cmd: &str) -> bool {
    program(cmd).is_some_and(|prog| find(prog).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programa_do_comando() {
        assert_eq!(program("claude --dangerously-skip-permissions"), Some("claude"));
        assert_eq!(program("FOO=1 codex"), Some(if cfg!(windows) { "FOO=1" } else { "codex" }));
        assert_eq!(program("   "), None);
        assert_eq!(program("\"C:/Program Files/x y.exe\" --z"), Some("C:/Program Files/x y.exe"));
        assert_eq!(program("\""), None);
        assert!(is_installed(if cfg!(windows) { "cmd /c ver" } else { "sh -c true" }));
        assert!(!is_installed("nao-existe-devtator-xyz"));
    }

    #[test]
    fn harness_e_permissao() {
        assert_eq!(preset(&Config::default().harness), Some((0, false))); // o padrão pede permissão
        assert_eq!(next_harness("claude", 1), "codex");
        assert_eq!(next_harness("claude --dangerously-skip-permissions", 1), "codex --yolo"); // mantém a escolha
        assert_eq!(next_harness("claude", -1), "kiro-cli chat");
        assert_eq!((next_harness("meu", 1).as_str(), next_harness("meu", -1).as_str()), ("claude", "kiro-cli chat"));
        for (_, ask, free) in HARNESSES {
            assert_eq!(switch_permission(ask).as_deref(), Some(free));
            assert_eq!(switch_permission(free).as_deref(), Some(ask));
        }
        assert_eq!(switch_permission("claude --model x"), None);
    }

    #[test]
    fn config_antiga_continua_valendo() {
        let old: Config = toml::from_str("base_dir = \"/srv\"\nharness = \"codex --yolo\"\n").unwrap();
        assert_eq!(old.base_dir, "/srv");
        assert_eq!(old.harness, "codex --yolo");
        assert_eq!(old.theme, theme::DEFAULT); // o resto vem do padrão
        assert!(old.theme_background);
        // opção que não existe mais (show_hidden, show_git_branch) é ignorada, não quebra a config
        assert!(toml::from_str::<Config>("show_hidden = true\nshow_git_branch = true\n").is_ok());
        assert!(toml::from_str::<Config>("rounded_corners = \"talvez\"").is_err());
    }

    #[cfg(unix)]
    fn link(to: &Path, at: &Path) {
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    /// Uma junção: o link que não precisa de permissão de administrador.
    #[cfg(windows)]
    fn link(to: &Path, at: &Path) {
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
        assert!(done.status.success());
    }

    /// O "Copiar como caminho" do Explorer põe aspas.
    #[cfg(windows)]
    #[test]
    fn pasta_entre_aspas() {
        let tmp = sys::resolve(&std::env::temp_dir()).unwrap();
        assert_eq!(resolve_dir(&format!(" \"{}\" ", tmp.display())), Some(tmp));
        assert_eq!(resolve_dir("\""), None);
    }

    #[test]
    fn busca_em_niveis() {
        let tmp = std::env::temp_dir().join(format!("devtator-find-{}", std::process::id()));
        for d in ["grupo/api/.git", "grupo/api/src", "grupo/sub/web/fundo", "grupo/node_modules/x", "vendor/y", "wt/src", ".oculta/z"] {
            fs::create_dir_all(tmp.join(d)).unwrap();
        }
        fs::write(tmp.join("wt/.git"), "gitdir: /x").unwrap(); // worktree
        link(&tmp.join("grupo"), &tmp.join("link"));

        // projeto, worktree, link e pasta ignorada aparecem no 1º nível, mas a busca não entra neles;
        // `fundo` está no 4º nível
        let found = find_subdirs(&tmp);
        let expected = ["grupo", "link", "vendor", "wt", ".oculta", "grupo/api", "grupo/sub", ".oculta/z", "grupo/sub/web"];
        assert_eq!(found, expected);
        // dentro de um projeto: só as subpastas diretas
        fs::create_dir_all(tmp.join("grupo/api/src/a")).unwrap();
        assert_eq!(find_subdirs(&tmp.join("grupo/api")), ["src", ".git"]);

        fs::write(tmp.join("grupo/api/.git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        assert_eq!(git_branch(&tmp.join("grupo/api")).as_deref(), Some("feat/x"));
        fs::write(tmp.join("wt/.git"), "gitdir: ../grupo/api/.git\n").unwrap();
        assert_eq!(git_branch(&tmp.join("wt")).as_deref(), Some("feat/x")); // worktree
        assert_eq!(git_branch(&tmp.join("grupo")), None);

        // teto de leituras: para sem travar
        for i in 0..SEARCH_MAX_READS + 50 {
            fs::create_dir_all(tmp.join(format!("muitas/{i:04}/x"))).unwrap();
        }
        let last = format!("{:04}/x", SEARCH_MAX_READS + 49);
        let found = find_subdirs(&tmp.join("muitas"));
        assert!(found.contains(&"0000/x".to_string()) && !found.contains(&last));
        fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn grava_comentado_e_le_de_volta() {
        let c = Config {
            base_dir: "/tmp/com \"aspas\" e espaço".into(),
            rounded_corners: false,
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
