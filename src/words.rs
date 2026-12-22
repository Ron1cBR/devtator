//! Compara as linhas de uma mudança: qual linha antiga virou qual linha nova, e o pedaço exato que
//! mudou em cada uma.
//!
//! O trabalho tem um teto por arquivo. Passando dele, a comparação fica mais simples, não mais lenta.

use std::ops::Range;

/// Linhas com menos que isto em comum não são a mesma linha.
const ALIKE: f32 = 0.45;
/// Só o começo de uma linha gigante é comparado.
const MAX_LINE: usize = 2000;
/// Teto de comparações entre linhas: num bloco, e no arquivo.
const MAX_BLOCK: usize = 10_000;
const MAX_LINES: usize = 200_000;
/// Teto de comparações entre palavras: num par de linhas, e no arquivo.
const MAX_PAIR: usize = 40_000;
const MAX_WORDS: usize = 5_000_000;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Word,
    Space,
    Sign,
}

/// Uma palavra, um espaço ou um sinal.
#[derive(Clone, Copy)]
struct Piece {
    start: u32,
    end: u32,
    hash: u32,
    kind: Kind,
}

impl Piece {
    /// Quanto o pedaço vale na semelhança. Espaço não conta.
    fn weight(&self) -> u32 {
        if self.kind == Kind::Space { 0 } else { self.end - self.start }
    }
}

fn same(a: &Piece, b: &Piece) -> bool {
    a.hash == b.hash && a.end - a.start == b.end - b.start
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Exact {
    pub start: u32,
    pub end: u32,
}

/// A comparação de um arquivo. Guarda a memória de trabalho, para não pedir de novo a cada bloco.
#[derive(Default)]
pub struct Compare {
    /// Pares (linha antiga, linha nova), em ordem.
    pub pairs: Vec<(u32, u32)>,
    /// Os trechos que mudaram, em ordem.
    pub exact: Vec<Exact>,

    pieces: Vec<Piece>,
    /// Os mesmos pedaços, em ordem de código, para medir a semelhança sem olhar a posição.
    sorted: Vec<(u32, u32)>,
    /// Pedaços de cada linha, e o peso dela.
    lines: Vec<(Range<usize>, u32)>,
    likes: Vec<f32>,
    best: Vec<f32>,
    table: Vec<u16>,
    kept: Vec<bool>,
    right: Vec<Exact>,
    lines_done: usize,
    words_done: usize,
}

impl Compare {
    /// Um bloco: as linhas antigas `old` viraram as novas `new`. `line` devolve onde a linha começa
    /// e o texto dela.
    pub fn block<'a>(&mut self, old: Range<usize>, new: Range<usize>, line: impl Fn(usize) -> (u32, &'a str)) {
        let (n, m) = (old.len(), new.len());
        if n == 0 || m == 0 {
            return;
        }
        self.pieces.clear();
        self.sorted.clear();
        self.lines.clear();
        for i in old.clone().chain(new.clone()) {
            let (start, text) = line(i);
            self.split(start, text);
        }

        let first = self.pairs.len();
        if n * m <= MAX_BLOCK && self.lines_done + n * m <= MAX_LINES {
            self.lines_done += n * m;
            self.align(n, m);
        } else {
            // bloco grande demais: a primeira com a primeira, a segunda com a segunda
            for i in 0..n.min(m) {
                if self.like(i, n + i) >= ALIKE {
                    self.pairs.push((i as u32, i as u32));
                }
            }
        }

        self.right.clear();
        for at in first..self.pairs.len() {
            let (a, b) = self.pairs[at];
            self.pairs[at] = (old.start as u32 + a, new.start as u32 + b);
            self.difference(self.lines[a as usize].clone(), self.lines[n + b as usize].clone());
        }
        // no texto, as linhas novas do bloco vêm depois de todas as antigas
        self.exact.append(&mut self.right);
    }

    fn split(&mut self, start: u32, text: &str) {
        let (bytes, first) = (text.as_bytes(), self.pieces.len());
        let mut i = 0;
        while i < bytes.len().min(MAX_LINE) {
            let b = bytes[i];
            let more = |f: &dyn Fn(u8) -> bool| bytes[i + 1..].iter().position(|b| !f(*b)).map_or(bytes.len(), |n| i + 1 + n);
            let (kind, end) = match b {
                b' ' | b'\t' => (Kind::Space, more(&|b| matches!(b, b' ' | b'\t'))),
                b'0'..=b'9' => (Kind::Word, more(&|b| is_word(b) || b == b'.')),
                _ if is_word(b) || b == b'$' => (Kind::Word, more(&is_word)),
                _ => (Kind::Sign, i + 1),
            };
            let hash = bytes[i..end].iter().fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193));
            let piece = Piece { start: start + i as u32, end: start + end as u32, hash, kind };
            self.pieces.push(piece);
            self.sorted.push((hash, piece.weight()));
            i = end;
        }
        self.sorted[first..].sort_unstable();
        let weight = self.sorted[first..].iter().map(|p| p.1).sum();
        self.lines.push((first..self.pieces.len(), weight));
    }

    /// Quanto as duas linhas têm em comum, de 0 a 1, sem olhar a ordem.
    fn like(&self, a: usize, b: usize) -> f32 {
        let ((a, x), (b, y)) = (&self.lines[a], &self.lines[b]);
        let total = x + y;
        if total == 0 || 2.0 * *x.min(y) as f32 / (total as f32) < ALIKE {
            return 0.0; // nem se a menor estivesse inteira dentro da maior
        }
        let (a, b) = (&self.sorted[a.clone()], &self.sorted[b.clone()]);
        let (mut i, mut j, mut common) = (0, 0, 0);
        while i < a.len() && j < b.len() {
            match a[i].cmp(&b[j]) {
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
                std::cmp::Ordering::Equal => {
                    common += a[i].1;
                    (i, j) = (i + 1, j + 1);
                }
            }
        }
        2.0 * common as f32 / total as f32
    }

    /// Casa cada linha antiga com a nova mais parecida, sem trocar a ordem delas.
    fn align(&mut self, n: usize, m: usize) {
        self.likes.clear();
        for i in 0..n {
            for j in 0..m {
                let like = self.like(i, n + j);
                self.likes.push(if like >= ALIKE { like } else { 0.0 });
            }
        }
        // melhor soma possível a partir de cada par, de trás para a frente
        let w = m + 1;
        self.best.clear();
        self.best.resize((n + 1) * w, 0.0);
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let like = self.likes[i * m + j];
                let pair = if like > 0.0 { like + self.best[(i + 1) * w + j + 1] } else { 0.0 };
                self.best[i * w + j] = pair.max(self.best[(i + 1) * w + j]).max(self.best[i * w + j + 1]);
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            let (like, best) = (self.likes[i * m + j], self.best[i * w + j]);
            if like > 0.0 && best == like + self.best[(i + 1) * w + j + 1] {
                self.pairs.push((i as u32, j as u32));
                (i, j) = (i + 1, j + 1);
            } else if best == self.best[(i + 1) * w + j] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }

    /// Os trechos diferentes entre duas linhas casadas.
    fn difference(&mut self, (a, x): (Range<usize>, u32), (b, y): (Range<usize>, u32)) {
        // o começo e o fim iguais saem da conta: quase sempre sobra bem pouco
        let (mut a, mut b, mut common) = (a, b, 0);
        while !a.is_empty() && !b.is_empty() && same(&self.pieces[a.start], &self.pieces[b.start]) {
            common += self.pieces[a.start].weight();
            (a.start, b.start) = (a.start + 1, b.start + 1);
        }
        while !a.is_empty() && !b.is_empty() && same(&self.pieces[a.end - 1], &self.pieces[b.end - 1]) {
            common += self.pieces[a.end - 1].weight();
            (a.end, b.end) = (a.end - 1, b.end - 1);
        }
        let (n, m) = (a.len(), b.len());
        self.kept.clear();
        self.kept.resize(n + m, false);
        if n * m <= MAX_PAIR && self.words_done + n * m <= MAX_WORDS {
            self.words_done += n * m;
            let w = m + 1;
            self.table.clear();
            self.table.resize((n + 1) * w, 0);
            let (p, t) = (&self.pieces, &mut self.table);
            for i in (0..n).rev() {
                for j in (0..m).rev() {
                    t[i * w + j] = match same(&p[a.start + i], &p[b.start + j]) {
                        true => t[(i + 1) * w + j + 1] + 1,
                        false => t[(i + 1) * w + j].max(t[i * w + j + 1]),
                    };
                }
            }
            let (mut i, mut j) = (0, 0);
            while i < n && j < m {
                if same(&p[a.start + i], &p[b.start + j]) {
                    common += p[a.start + i].weight();
                    (self.kept[i], self.kept[n + j]) = (true, true);
                    (i, j) = (i + 1, j + 1);
                } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                    i += 1;
                } else {
                    j += 1;
                }
            }
        }
        if 2.0 * common as f32 / ((x + y) as f32) < ALIKE {
            return;
        }
        let (old, new) = (self.exact.len(), self.right.len());
        ranges(&self.pieces[a.clone()], &self.kept[..n], true, &mut self.exact);
        ranges(&self.pieces[b.clone()], &self.kept[n..], true, &mut self.right);
        if (old, new) == (self.exact.len(), self.right.len()) {
            // só mudaram os espaços: aí são eles que aparecem
            ranges(&self.pieces[a], &self.kept[..n], false, &mut self.exact);
            ranges(&self.pieces[b], &self.kept[n..], false, &mut self.right);
        }
    }
}

/// Junta os pedaços que mudaram em trechos. Um espaço ou sinal igual no meio não separa dois trechos,
/// e `trim` tira os espaços das pontas.
fn ranges(pieces: &[Piece], kept: &[bool], trim: bool, out: &mut Vec<Exact>) {
    let changed = |i: usize| i < pieces.len() && !kept[i];
    let mut i = 0;
    while i < pieces.len() {
        if kept[i] {
            i += 1;
            continue;
        }
        let first = i;
        while changed(i) || i < pieces.len() && pieces[i].kind != Kind::Word && changed(i + 1) {
            i += 1;
        }
        let mut range = first..i;
        while trim && !range.is_empty() && pieces[range.start].kind == Kind::Space {
            range.start += 1;
        }
        while trim && !range.is_empty() && pieces[range.end - 1].kind == Kind::Space {
            range.end -= 1;
        }
        if !range.is_empty() {
            out.push(Exact { start: pieces[range.start].start, end: pieces[range.end - 1].end });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compara dois blocos de linhas. Devolve os pares e os trechos.
    fn compare(old: &[&str], new: &[&str]) -> (Vec<(u32, u32)>, Vec<String>) {
        let text = [old, new].concat().join("\n");
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        let line = |i: usize| (starts[i] as u32, text[starts[i]..].split('\n').next().unwrap());
        let mut c = Compare::default();
        c.block(0..old.len(), old.len()..old.len() + new.len(), line);
        assert!(c.exact.is_sorted_by_key(|e| e.start));
        let exact = c.exact.iter().map(|e| text[e.start as usize..e.end as usize].to_string()).collect();
        (c.pairs, exact)
    }

    #[test]
    fn acha_o_trecho_exato() {
        let one = |a, b| compare(&[a], &[b]).1;
        assert_eq!(one("  return peso * 1.2;", "  return peso * faixa;"), ["1.2", "faixa"]);
        assert_eq!(one("f(a)", "f(a, b)"), [", b"]);
        assert_eq!(one("tag: \"1.4.0\"", "tag: \"1.5.0\""), ["1.4.0", "1.5.0"]);
        // um sinal igual no meio não corta o trecho em dois
        assert_eq!(one("total = this.valor;", "total = that.preco;"), ["this.valor", "that.preco"]);
        assert_eq!(one("  a(b)", "    a(b)"), ["  ", "    "]); // só o recuo
        assert!(one("let x = 1;", "print!(\"oi\")").is_empty()); // outra linha
    }

    #[test]
    fn casa_as_linhas_parecidas() {
        let old = ["fn soma(a: u32) {", "    a + 1"];
        let new = ["fn soma(a: u64) {", "    let b = 2;", "    println!(\"{b}\");", "    a + b + 1"];
        assert_eq!(compare(&old, &new).0, [(0, 2), (1, 5)]);
        assert_eq!(compare(&["", "x"], &["", "y"]).0, []);
        // bloco enorme: um a um, sem demorar
        let line = |i: usize, x: &str| format!("linha {i} igual em quase tudo {x}");
        let (old, new): (Vec<_>, Vec<_>) = (0..300).map(|i| (line(i, "a"), line(i, "b"))).unzip();
        fn refs(v: &[String]) -> Vec<&str> {
            v.iter().map(String::as_str).collect()
        }
        let (pairs, exact) = compare(&refs(&old), &refs(&new));
        assert_eq!((pairs.len(), exact.len()), (300, 600));
        assert_eq!(pairs[299], (299, 599));
    }

    #[test]
    fn linha_gigante() {
        let (a, b) = ("x ".repeat(50_000) + "a", "x ".repeat(50_000) + "b");
        assert_eq!(compare(&[&a], &[&b]).0, [(0, 1)]);
    }
}
