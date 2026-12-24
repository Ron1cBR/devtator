//! A área de transferência do computador.

use crate::sys;

pub fn copy(text: &str) {
    if !sys::copy(text) {
        // o próprio terminal, se ele aceitar. Vale também por SSH
        drop(sys::write_out(format!("\x1b]52;c;{}\x07", base64(text.as_bytes())).as_bytes()));
    }
}

pub fn can_read() -> bool {
    sys::can_paste()
}

pub fn read() -> Option<String> {
    sys::paste()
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
}
