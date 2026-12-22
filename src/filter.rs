//! Separa o que um programa escreve: o que é desenho vai para o emulador, o que é conversa com o
//! terminal (teclado, colagem, perguntas de cor, notificações) vai para o terminal de verdade.
//!
//! O título da janela e o mouse ficam com o devtator, então os pedidos do programa param aqui.
//!
//! O harness e o terminal da sessão dividem um teclado só. Por isso o filtro guarda os ajustes que
//! cada um pediu: ao trocar de um para o outro, eles são desfeitos e refeitos.

use std::collections::BTreeSet;

/// Sequência maior que isso é solta como está, para nunca prender a saída.
const MAX_HELD: usize = 1 << 20;
/// Modos `?n` que mudam o que o terminal manda para o programa: setas, piscar do cursor, foco,
/// colagem e aviso de tema.
const FORWARDED: [u16; 5] = [1, 12, FOCUS, 2004, 2031];
/// Avisar quando o programa ganha e perde o teclado.
const FOCUS: u16 = 1004;
/// Quantos níveis do protocolo novo de teclado guardar. Os terminais também têm um teto.
const MAX_KEYS: usize = 16;

/// Um pedaço da saída, na ordem em que chegou.
#[derive(Debug, PartialEq)]
pub enum Part<'a> {
    Screen(&'a [u8]),
    /// Notificação e área de transferência: vale sempre.
    Terminal(&'a [u8]),
    /// Ajuste do teclado ou do cursor: só vale enquanto o teclado for deste programa.
    Setting(&'a [u8]),
    /// Pergunta: a resposta chega pelo teclado.
    Question(&'a [u8]),
    /// `ESC [ 6 n`: onde está o cursor? Quem sabe é o emulador.
    AskCursor,
    /// `ESC [ ? 2026 $ p`: você sabe esperar o quadro ficar pronto?
    AskSync,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Text,
    Esc,
    /// `ESC (` e parecidos: falta a letra final.
    EscMore,
    Csi,
    /// OSC, DCS e outros textos que terminam em BEL ou `ESC \`.
    Str,
    StrEsc,
}

pub struct Filter {
    state: State,
    held: Vec<u8>,
    out: Vec<u8>,
    /// `ESC ( 0`: as letras viram traços de caixa.
    lines: bool,
    /// O programa está no meio de um quadro (`?2026h`): esperar o fim para desenhar.
    pub sync: bool,

    // os ajustes que o programa pediu
    modes: BTreeSet<u16>,
    /// Protocolo novo de teclado: o nível de base e os que o programa empilhou em cima.
    keys: Vec<u16>,
    /// `modifyOtherKeys`, teclado numérico e forma do cursor. Vazio = o normal.
    other_keys: Vec<u8>,
    keypad: bool,
    cursor: Vec<u8>,
}

impl Filter {
    pub fn new() -> Self {
        Self {
            state: State::Text,
            held: Vec::new(),
            out: Vec::new(),
            lines: false,
            sync: false,
            modes: BTreeSet::new(),
            keys: vec![0],
            other_keys: Vec::new(),
            keypad: false,
            cursor: Vec::new(),
        }
    }

    // ---- os ajustes ----

    /// Refaz no terminal tudo o que o programa pediu.
    pub fn apply(&self) -> Vec<u8> {
        let mut out: Vec<u8> = self.modes.iter().flat_map(|m| set_mode(*m, true).into_bytes()).collect();
        if self.keys[0] != 0 {
            out.extend(format!("\x1b[={}u", self.keys[0]).bytes());
        }
        out.extend(self.keys[1..].iter().flat_map(|level| format!("\x1b[>{level}u").into_bytes()));
        out.extend(&self.other_keys);
        if self.keypad {
            out.extend(b"\x1b=");
        }
        out.extend(&self.cursor);
        out
    }

    /// Desfaz no terminal tudo o que o programa pediu.
    pub fn undo(&self) -> Vec<u8> {
        let mut out: Vec<u8> = self.modes.iter().flat_map(|m| set_mode(*m, false).into_bytes()).collect();
        if self.keys.len() > 1 {
            out.extend(format!("\x1b[<{}u", self.keys.len() - 1).bytes());
        }
        if self.keys[0] != 0 {
            out.extend(b"\x1b[=0u");
        }
        for (on, off) in [(!self.other_keys.is_empty(), "\x1b[>4m"), (self.keypad, "\x1b>"), (!self.cursor.is_empty(), "\x1b[0 q")] {
            if on {
                out.extend(off.bytes());
            }
        }
        out
    }

    /// O programa quer saber quando ganha e perde o teclado?
    pub fn wants_focus(&self) -> bool {
        self.modes.contains(&FOCUS)
    }

    pub fn feed(&mut self, input: &[u8], sink: &mut impl FnMut(Part)) {
        for &b in input {
            if self.state != State::Text {
                self.sequence(b, sink);
            } else if b == 0x1b {
                self.held.push(b);
                self.state = State::Esc;
            } else if self.lines && (0x60..0x7f).contains(&b) {
                let c = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·".chars().nth(b as usize - 0x60);
                self.out.extend(c.unwrap_or(' ').encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                self.out.push(b);
            }
        }
        self.emit(sink);
    }

    /// Entrega o desenho acumulado, para manter a ordem com o que vem depois.
    fn emit(&mut self, sink: &mut impl FnMut(Part)) {
        if !self.out.is_empty() {
            sink(Part::Screen(&self.out));
            self.out.clear();
        }
    }

    fn sequence(&mut self, b: u8, sink: &mut impl FnMut(Part)) {
        // CAN e SUB cancelam; ESC no meio de uma sequência começa outra
        if self.state != State::Str && self.state != State::StrEsc && matches!(b, 0x18 | 0x1a | 0x1b) {
            self.held.clear();
            self.state = State::Text;
            if b == 0x1b {
                self.held.push(b);
                self.state = State::Esc;
            }
            return;
        }
        self.held.push(b);
        match (self.state, b) {
            (State::Esc, b'[') => self.state = State::Csi,
            (State::Esc, b']' | b'P' | b'X' | b'^' | b'_') => self.state = State::Str,
            (State::Esc | State::EscMore, 0x20..=0x2f) => self.state = State::EscMore,
            (State::Esc, _) => {
                match b {
                    b'D' => self.held = b"\n".to_vec(), // o emulador não conhece estes dois
                    b'E' => self.held = b"\r\n".to_vec(),
                    b'=' | b'>' => {
                        self.keypad = b == b'=';
                        return self.setting(sink);
                    }
                    b'c' => self.reset(sink),
                    _ => {}
                }
                self.screen();
            }
            (State::EscMore, _) => {
                if self.held[1] == b'(' {
                    self.lines = b == b'0';
                }
                self.drop();
            }
            (State::Csi, 0x40..=0x7e) => self.csi(b, sink),
            (State::Str, 0x07) => self.string(sink),
            (State::Str, 0x1b) => self.state = State::StrEsc,
            (State::StrEsc, b'\\') => self.string(sink),
            (State::StrEsc, _) => self.state = State::Str,
            _ => {}
        }
        if self.held.len() > MAX_HELD {
            self.drop();
        }
    }

    /// `ESC c`, do comando `reset`: tudo volta ao normal, inclusive o que um programa que quebrou
    /// deixou ligado.
    fn reset(&mut self, sink: &mut impl FnMut(Part)) {
        self.emit(sink);
        let undo = self.undo();
        if !undo.is_empty() {
            sink(Part::Setting(&undo));
        }
        *self = Self { held: std::mem::take(&mut self.held), out: std::mem::take(&mut self.out), ..Self::new() };
    }

    // ---- os destinos de uma sequência completa ----

    fn drop(&mut self) {
        self.held.clear();
        self.state = State::Text;
    }

    fn screen(&mut self) {
        self.out.append(&mut self.held);
        self.state = State::Text;
    }

    fn terminal(&mut self, sink: &mut impl FnMut(Part)) {
        self.emit(sink);
        sink(Part::Terminal(&self.held));
        self.drop();
    }

    fn setting(&mut self, sink: &mut impl FnMut(Part)) {
        self.emit(sink);
        sink(Part::Setting(&self.held));
        self.drop();
    }

    fn question(&mut self, sink: &mut impl FnMut(Part)) {
        self.emit(sink);
        sink(Part::Question(&self.held));
        self.drop();
    }

    fn csi(&mut self, end: u8, sink: &mut impl FnMut(Part)) {
        let args = String::from_utf8_lossy(&self.held[2..self.held.len() - 1]).into_owned();
        match (args.as_bytes().first(), end) {
            (Some(b'?'), b'h' | b'l') => return self.modes(&args[1..], end == b'h', sink),
            (_, b'n') if args == "6" => {
                self.emit(sink);
                sink(Part::AskCursor);
                return self.drop();
            }
            (_, b'p') if args == "?2026$" => {
                self.emit(sink);
                sink(Part::AskSync);
                return self.drop();
            }
            // protocolos de teclado e a forma do cursor
            (Some(b'>' | b'<' | b'='), b'u') => self.keyboard(&args),
            (Some(b'>'), b'm') => {
                let on = args.starts_with(">4;") && !args.ends_with(";0");
                self.other_keys = if on { self.held.clone() } else { Vec::new() };
            }
            (_, b'q') if args.ends_with(' ') => {
                let normal = matches!(args.as_str(), " " | "0 ");
                self.cursor = if normal { Vec::new() } else { self.held.clone() };
            }
            // perguntas: teclado, estado, versão, modos
            (Some(b'?'), b'u') | (_, b'n' | b'c') | (Some(b'>'), b'q') => return self.question(sink),
            (_, b'p') if args.ends_with('$') => return self.question(sink),
            // guardar e devolver o cursor: o emulador só conhece a outra forma
            (None, b's') => {
                self.held = b"\x1b7".to_vec();
                return self.screen();
            }
            (None, b'u') => {
                self.held = b"\x1b8".to_vec();
                return self.screen();
            }
            (_, b't') => return self.drop(), // tamanho e título da janela são do devtator
            _ => return self.screen(),
        }
        self.setting(sink);
    }

    /// `> nível`: empilha. `< quantos`: volta. `= nível ; 1 troca, 2 soma, 3 tira`: muda o de cima.
    fn keyboard(&mut self, args: &str) {
        let mut n = args[1..].split(';').map(|n| n.parse::<u16>().ok());
        let (first, second) = (n.next().flatten(), n.next().flatten());
        let level = first.unwrap_or(0);
        match args.as_bytes()[0] {
            b'>' => {
                if self.keys.len() > MAX_KEYS {
                    self.keys.remove(1); // o mais antigo, como nos terminais
                }
                self.keys.push(level);
            }
            b'<' => self.keys.truncate(self.keys.len().saturating_sub(first.unwrap_or(1) as usize).max(1)),
            _ => {
                if let Some(top) = self.keys.last_mut() {
                    *top = match second {
                        Some(2) => *top | level,
                        Some(3) => *top & !level,
                        _ => level,
                    };
                }
            }
        }
    }

    /// `ESC [ ? 1 ; 25 h`: cada modo pode ter um dono diferente.
    fn modes(&mut self, list: &str, on: bool, sink: &mut impl FnMut(Part)) {
        for mode in list.split(';').filter_map(|m| m.parse::<u16>().ok()) {
            if mode == 2026 {
                self.sync = on;
            } else if FORWARDED.contains(&mode) {
                if on { self.modes.insert(mode) } else { self.modes.remove(&mode) };
                self.emit(sink);
                sink(Part::Setting(set_mode(mode, on).as_bytes()));
            }
            // o emulador guarda também os modos repassados: a roda do mouse usa o das setas
            self.out.extend(set_mode(mode, on).as_bytes());
        }
        self.drop();
    }

    fn string(&mut self, sink: &mut impl FnMut(Part)) {
        let body = &self.held[2..];
        let osc = self.held[1] == b']';
        let number: String = body.iter().take_while(|b| b.is_ascii_digit()).map(|b| *b as char).collect();
        match (osc, number.as_str()) {
            // só perguntar a cor
            (true, "4" | "10" | "11" | "12") if body.contains(&b'?') => self.question(sink),
            // notificação e área de transferência
            (true, "9" | "52" | "99" | "777") => self.terminal(sink),
            (false, _) if self.held[1] == b'P' && (body.starts_with(b"+q") || body.starts_with(b"$q")) => {
                self.question(sink)
            }
            _ => self.drop(),
        }
    }
}

pub fn set_mode(mode: u16, on: bool) -> String {
    format!("\x1b[?{mode}{}", if on { 'h' } else { 'l' })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (tela, terminal, perguntas)
    fn run(f: &mut Filter, chunks: &[&[u8]]) -> (String, String, usize) {
        let (mut screen, mut terminal, mut asks) = (Vec::new(), Vec::new(), 0);
        for chunk in chunks {
            f.feed(chunk, &mut |part| match part {
                Part::Screen(b) => screen.extend(b),
                Part::Terminal(b) | Part::Setting(b) | Part::Question(b) => terminal.extend(b),
                Part::AskCursor | Part::AskSync => asks += 1,
            });
        }
        (String::from_utf8(screen).unwrap(), String::from_utf8(terminal).unwrap(), asks)
    }

    #[test]
    fn cada_sequencia_vai_para_o_dono() {
        let mut f = Filter::new();
        let same = "olá \x1b[1;31mvermelho\x1b[0m\r\n\x1b[3;5r\x1b[2J\x1b[?25l\x1b[?1049h\x1b[?1003h";
        assert_eq!(run(&mut f, &[same.as_bytes()]), (same.into(), String::new(), 0));
        // título e links somem
        assert_eq!(run(&mut f, &[b"a\x1b]0;t\x07b\x1b]2;x\x1b\\c\x1b[22;0td\x1b]8;;http://x\x07e"]).0, "abcde");
        // perguntas e teclado vão para o terminal
        let talk = "\x1b]11;?\x07\x1b[c\x1b[>0q\x1b[>1u\x1b[>4;2m\x1b[?u\x1b[2 q\x1b]52;c;YQ==\x07\x1bP+q544e\x1b\\";
        assert_eq!(run(&mut f, &[talk.as_bytes()]), (String::new(), talk.into(), 0));
        assert_eq!((&f.keys[..], &f.other_keys[..]), (&[0, 1][..], &b"\x1b[>4;2m"[..]));
        assert_eq!(run(&mut f, &[b"\x1b[6n\x1b[?2026$p"]).2, 2);
        // um modo de cada dono na mesma sequência
        assert_eq!(run(&mut f, &[b"\x1b[?25;2004h"]), ("\x1b[?25h\x1b[?2004h".into(), "\x1b[?2004h".into(), 0));
        assert!(f.modes.contains(&2004));
        run(&mut f, &[b"\x1b[?2004l\x1b[?2026h"]);
        assert!(f.modes.is_empty() && f.sync);
        assert_eq!(f.undo(), b"\x1b[<1u\x1b[>4m\x1b[0 q");
        // o que o emulador não conhece é traduzido
        assert_eq!(run(&mut f, &[b"\x1b[s\x1b[u\x1bE\x1b(0lqk\x1b(Bq"]).0, "\x1b7\x1b8\r\n┌─┐q");
    }

    #[test]
    fn desfaz_e_refaz_os_ajustes() {
        let mut f = Filter::new();
        assert!(f.apply().is_empty() && f.undo().is_empty());
        run(&mut f, &[b"\x1b[?1;1004;2004h\x1b[=5u\x1b[>1u\x1b[>3u\x1b[=4;2u\x1b=\x1b[6 q"]);
        assert!(f.wants_focus());
        assert_eq!(f.apply(), b"\x1b[?1h\x1b[?1004h\x1b[?2004h\x1b[=5u\x1b[>1u\x1b[>7u\x1b=\x1b[6 q");
        assert_eq!(f.undo(), b"\x1b[?1l\x1b[?1004l\x1b[?2004l\x1b[<2u\x1b[=0u\x1b>\x1b[0 q");
        // o programa desfez tudo sozinho, inclusive voltando mais do que empilhou
        run(&mut f, &[b"\x1b[?1;1004;2004l\x1b[<9u\x1b[=0u\x1b>\x1b[ q"]);
        assert!(f.apply().is_empty() && f.undo().is_empty());

        // um programa que quebrou, e o `reset` depois dele
        run(&mut f, &[b"\x1b[?1h\x1b[>1u\x1b(0"]);
        assert_eq!(run(&mut f, &[b"a\x1bcq"]), ("▒\x1bcq".into(), "\x1b[?1l\x1b[<1u".into(), 0));
        assert!(f.apply().is_empty());
        // empilhar sem parar não gasta memória
        (0..1000).for_each(|_| drop(run(&mut f, &[b"\x1b[>1u"])));
        assert_eq!(f.keys.len(), MAX_KEYS + 1);
    }

    #[test]
    fn cortar_em_qualquer_ponto_nao_muda_nada() {
        let text = "é\x1b[1;32mção\x1b]0;t\x07 ❯\x1b[?2004h😀\x1b]11;?\x1b\\fim".as_bytes();
        let whole = run(&mut Filter::new(), &[text]);
        for cut in 0..text.len() {
            assert_eq!(run(&mut Filter::new(), &[&text[..cut], &text[cut..]]), whole);
        }
    }
}
