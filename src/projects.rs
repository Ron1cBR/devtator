//! A cor de cada projeto no header, para reconhecer uma janela sem ler.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::config;
use crate::theme::PROJECT_COLORS;

const HEADER: &str = "#? Cor de cada projeto no header do devtator, de 1 a 8 (project_1 a project_8 no tema).\n\
                      #? O devtator escreve aqui. Clicar no nome do projeto passa para a próxima.\n\n";

fn path() -> PathBuf {
    config::dir().join("cores.toml")
}

/// A cor de `dir`, a partir de zero. Na primeira vez, a menos usada.
pub fn color(dir: &Path) -> usize {
    color_in(&path(), dir)
}

/// Passa `dir` para a próxima cor.
pub fn next_color(dir: &Path) -> usize {
    let file = path();
    let color = (color_in(&file, dir) + 1) % PROJECT_COLORS;
    save(&file, dir, color);
    color
}

fn color_in(file: &Path, dir: &Path) -> usize {
    let table = read(file).unwrap_or_default();
    if let Some(color) = table.get(&key(dir)).and_then(index) {
        return color;
    }
    let mut used = [0; PROJECT_COLORS];
    table.values().filter_map(index).for_each(|color| used[color] += 1);
    let color = (0..PROJECT_COLORS).min_by_key(|color| used[*color]).unwrap_or(0);
    save(file, dir, color);
    color
}

fn key(dir: &Path) -> String {
    dir.display().to_string()
}

fn index(value: &toml::Value) -> Option<usize> {
    let n = usize::try_from(value.as_integer()?).ok()?;
    (1..=PROJECT_COLORS).contains(&n).then(|| n - 1)
}

/// None se o arquivo existe mas não dá para entender: aí ele fica como você deixou.
fn read(file: &Path) -> Option<toml::Table> {
    match fs::read_to_string(file) {
        Ok(text) => text.parse().ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(toml::Table::new()),
        Err(_) => None,
    }
}

/// Melhor esforço: sem conseguir gravar, a cor vale só para esta sessão.
fn save(file: &Path, dir: &Path, color: usize) {
    // lê de novo: outra janela pode ter gravado a cor dela
    let Some(mut table) = read(file) else { return };
    table.retain(|dir, _| Path::new(dir).is_dir());
    table.insert(key(dir), toml::Value::Integer(color as i64 + 1));
    let _ = config::write(file, &format!("{HEADER}{table}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_projeto_com_a_sua_cor() {
        let tmp = std::env::temp_dir().join(format!("devtator-cores-{}", std::process::id()));
        let quote = if cfg!(windows) { '\'' } else { '"' }; // o Windows não aceita aspas no nome
        let dirs: Vec<PathBuf> = (0..PROJECT_COLORS + 1).map(|i| tmp.join(format!("p {quote}{i}"))).collect();
        dirs.iter().for_each(|dir| fs::create_dir_all(dir).unwrap());
        let file = tmp.join("cfg/cores.toml");

        let colors: Vec<usize> = dirs.iter().map(|dir| color_in(&file, dir)).collect();
        assert_eq!(colors, [0, 1, 2, 3, 4, 5, 6, 7, 0]); // só repete depois de usar todas
        assert_eq!(color_in(&file, &dirs[3]), 3); // e não muda mais
        save(&file, &dirs[3], 7);
        assert_eq!(color_in(&file, &dirs[3]), 7);

        // pasta apagada sai na próxima gravação, e a cor dela fica livre
        fs::remove_dir(&dirs[1]).unwrap();
        fs::create_dir(tmp.join("novo")).unwrap();
        assert_eq!(color_in(&file, &tmp.join("novo")), 3);
        assert!(!read(&file).unwrap().contains_key(&key(&dirs[1])));

        // número fora da faixa conta como sem cor; arquivo com erro não é regravado
        fs::write(&file, format!("{:?} = 9\n", key(&dirs[2]))).unwrap();
        assert_eq!(color_in(&file, &dirs[2]), 0);
        fs::write(&file, "isso não é toml").unwrap();
        assert_eq!(color_in(&file, &dirs[2]), 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), "isso não é toml");
        fs::remove_dir_all(&tmp).unwrap();
    }
}
