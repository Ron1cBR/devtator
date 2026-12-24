//! O que muda de um sistema para o outro: o pseudo-terminal, a espera do loop, o acesso direto ao
//! terminal de verdade, a área de transferência e os processos. O resto do devtator não sabe em que
//! sistema está. Ver docs/specs/13-windows.md

use std::process::ExitStatus;

#[cfg(windows)]
mod conpty;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

/// Como está um programa.
pub enum State {
    Running,
    /// Pausado com Ctrl+Z. No Windows não existe.
    #[cfg_attr(windows, allow(dead_code))]
    Stopped,
    Ended(ExitStatus),
}

/// O que aconteceu durante a espera.
#[derive(Default)]
pub struct Woke {
    pub keys: bool,
    /// Um programa terminou, a janela mudou de tamanho ou pediram para fechar.
    pub signal: bool,
    pub diff: bool,
    /// Na ordem dos programas pedidos: dá para ler, dá para escrever.
    pub programs: Vec<(bool, bool)>,
}

/// Quem lê o teclado, e como.
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(unix, allow(dead_code))]
pub enum Keyboard {
    /// O crossterm, sem o mouse: a seleção de texto é do terminal.
    Keys,
    /// O crossterm, com o mouse.
    Mouse,
    /// A sessão, que recebe os bytes como o terminal manda.
    Bytes,
}

/// Um instante no horário local.
#[derive(Clone, Copy)]
pub struct Local {
    pub year: i64,
    /// O dia do ano, a partir de zero.
    pub day_of_year: i64,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}
