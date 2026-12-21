//! Arquivos do devtator (config e recentes) e consultas ao sistema de arquivos.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_BASE: &str = "/var/www";
const MAX_RECENTS: usize = 20;

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    pub base_dir: String,
    pub harness: String,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn dir() -> PathBuf {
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

pub fn save(config: &Config) -> io::Result<()> {
    fs::create_dir_all(dir())?;
    fs::write(path(), toml::to_string(config).map_err(io::Error::other)?)
}

pub fn load_recents() -> Vec<PathBuf> {
    fs::read_to_string(recents_path())
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

pub fn save_recent(recents: &[PathBuf], opened: &Path) -> io::Result<()> {
    let mut list = vec![opened.to_path_buf()];
    list.extend(recents.iter().filter(|r| *r != opened).cloned());
    list.truncate(MAX_RECENTS);
    let text: String = list.iter().map(|r| format!("{}\n", r.display())).collect();
    fs::create_dir_all(dir())?;
    fs::write(recents_path(), text)
}

/// Subpastas visíveis (sem as que começam com `.`), em ordem alfabética sem diferenciar maiúsculas.
pub fn list_subdirs(dir: &Path) -> Vec<String> {
    // ponytail: nomes que não são UTF-8 ficam de fora
    let mut names: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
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
}
