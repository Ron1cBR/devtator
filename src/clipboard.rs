//! A área de transferência do computador, pelos programas que já existem para isso.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use crate::{config, pty};

/// Quanto esperar por um programa que não responde.
const WAIT: Duration = Duration::from_secs(1);
const X11: [&str; 3] = ["xclip", "-selection", "clipboard"];

/// Os comandos de copiar e de ler. None sem tela gráfica ou sem o programa instalado.
fn tools() -> Option<(&'static [&'static str], &'static [&'static str])> {
    let has = |var: &str| std::env::var_os(var).is_some_and(|v| !v.is_empty());
    if has("WAYLAND_DISPLAY") && config::is_installed("wl-copy") {
        return Some((&["wl-copy"], &["wl-paste", "--no-newline"]));
    }
    (has("DISPLAY") && config::is_installed("xclip")).then_some((&X11, &["xclip", "-selection", "clipboard", "-o"]))
}

fn command(line: &[&str]) -> Command {
    let mut command = Command::new(line[0]);
    // grupo próprio: quem guarda o texto copiado continua vivo depois que a janela fecha
    command.args(&line[1..]).stderr(Stdio::null()).process_group(0);
    command
}

/// Recolhe o processo. Se ele não sair a tempo, é encerrado.
fn finish(mut child: Child, end: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub fn copy(text: &str) {
    let done = tools().is_some_and(|(copy, _)| {
        let Ok(mut child) = command(copy).stdin(Stdio::piped()).stdout(Stdio::null()).spawn() else { return false };
        let Some(mut stdin) = child.stdin.take() else { return false };
        // em outra thread: um programa que não lê prenderia a escrita
        let text = text.to_string();
        std::thread::spawn(move || drop(stdin.write_all(text.as_bytes())));
        finish(child, Instant::now() + WAIT)
    });
    if !done {
        // o próprio terminal, se ele aceitar. Vale também por SSH
        drop(pty::write_out(format!("\x1b]52;c;{}\x07", base64(text.as_bytes())).as_bytes()));
    }
}

pub fn can_read() -> bool {
    tools().is_some()
}

pub fn read() -> Option<String> {
    let (_, read) = tools()?;
    let mut child = command(read).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let (done, wait) = channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = done.send(out);
    });
    let end = Instant::now() + WAIT;
    let out = wait.recv_timeout(WAIT).ok();
    let ok = finish(child, end);
    out.filter(|_| ok).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// O texto como se fosse digitado. Sem caracteres de comando: um texto copiado de um site não pode
/// mexer no terminal nem sair do modo de colagem. `whole`: o programa sabe receber uma colagem.
pub fn as_typed(text: &str, whole: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let clean: String = text.chars().filter(|c| matches!(c, '\r' | '\t') || !c.is_control()).collect();
    if whole { format!("\x1b[200~{clean}\x1b[201~").into_bytes() } else { clean.into_bytes() }
}

fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for three in data.chunks(3) {
        let n = (0..3).fold(0, |n, i| n << 8 | *three.get(i).unwrap_or(&0) as usize);
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[n >> (18 - 6 * i) & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_colado_nao_vira_comando() {
        assert_eq!(as_typed("ls\r\npwd\n", false), b"ls\rpwd\r");
        assert_eq!(as_typed("a\x1b[201~\trm\x03\u{9b}é", true), "\x1b[200~a[201~\trmé\x1b[201~".as_bytes());
    }

    #[test]
    fn base64_com_e_sem_sobra() {
        assert_eq!(["", "a", "ab", "abc", "olá!"].map(|s| base64(s.as_bytes())), ["", "YQ==", "YWI=", "YWJj", "b2zDoSE="]);
    }

    #[test]
    fn programa_travado_nao_prende() {
        let start = Instant::now();
        let child = command(&["sleep", "30"]).spawn().unwrap();
        assert!(!finish(child, start + Duration::from_millis(50)));
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
