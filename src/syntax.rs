//! As cores do código no diff: um leitor simples por linguagem, uma linha de cada vez.
//!
//! Ele não entende o programa, só reconhece palavras, textos, números e comentários. Em troca é
//! instantâneo e quase não usa memória.

/// Linha maior que isso (código minificado) fica sem cores.
const MAX_LINE: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Token {
    Plain,
    Keyword,
    /// Palavras que mudam o caminho do programa: `if`, `for`, `return`.
    Control,
    Function,
    Text,
    Number,
    Comment,
    Type,
    Variable,
    /// Os sinais das tags do HTML.
    Faint,
}
pub const TOKENS: usize = 10;

/// Onde uma cor começa no texto, em 4 bytes: 28 bits da posição e 4 da cor.
#[derive(Clone, Copy)]
pub struct Run(u32);

impl Run {
    fn new(at: usize, token: Token) -> Self {
        Self((at as u32) << 4 | token as u32)
    }

    pub fn at(self) -> u32 {
        self.0 >> 4
    }

    pub fn token(self) -> usize {
        (self.0 & 15) as usize
    }
}

/// O que ficou aberto numa linha e continua na próxima.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct State {
    open: Open,
    /// Chaves abertas dentro de cada `${` de um texto com crase.
    braces: [u8; 4],
    levels: u8,
    // HTML
    page: Page,
    /// Aspas abertas no valor de um atributo.
    quote: u8,
    /// O que vem quando a tag atual fechar.
    then: Page,
    /// Dentro de `<?php`, e o que estava aberto fora dele.
    php: bool,
    outside: Open,
    // CSS: nível das chaves, e se está no valor de uma propriedade
    depth: u16,
    value: bool,
    /// YAML: recuo da chave que abriu um texto com `|` ou `>`.
    block: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Open {
    #[default]
    None,
    /// `/* */`, e quantos dentro de outros (só em Rust).
    Comment(u8),
    Quote(u8),
    /// `"""` ou `'''`.
    Triple(u8),
    /// `r#"` do Rust, com o número de `#`.
    Raw(u8),
    /// `<<<FIM` do PHP, com o código da palavra final.
    Here(u32),
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Page {
    #[default]
    Text,
    Tag,
    Comment,
    Script,
    Style,
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Go,
    Php,
    Rust,
    Python,
    Dart,
    Json,
    Js,
}

enum Format {
    Code,
    Css { slashes: bool },
    Page,
    Yaml,
}

/// Palavras de uma linguagem, em ordem alfabética.
struct Words {
    lang: Lang,
    list: Vec<(&'static str, Token, bool)>,
    /// Para cada primeira letra, um bit por tamanho que existe: descarta quase todo nome sem procurar.
    sizes: [u16; 128],
}

/// Um `~` na frente marca a palavra que também serve de nome: `type` em `{ type: 1 }`.
const WORDS: [(Lang, &str, &str, &str); 7] = [
    (
        Lang::Go,
        "break case continue default defer else fallthrough for go goto if import package range return select switch",
        "chan const false func interface iota map nil struct true type var",
        "any bool byte complex128 complex64 error float32 float64 int int16 int32 int64 int8 rune string uint uint16 uint32 uint64 uint8 uintptr",
    ),
    (
        Lang::Php,
        "as break case catch continue declare default do else elseif endfor endforeach endif endswitch endwhile finally for foreach goto if include include_once match require require_once return switch throw try while yield",
        "abstract and class clone const echo enum extends false final fn function global implements instanceof insteadof interface namespace new null or parent print private protected public readonly self static trait true use var xor",
        "array bool callable float int iterable mixed never object string void",
    ),
    (
        Lang::Rust,
        "await break continue else for if in loop match return while yield",
        "as async const crate dyn enum extern false fn impl let mod move mut pub ref self static struct super trait true type unsafe use where",
        "Self bool char f32 f64 i128 i16 i32 i64 i8 isize str u128 u16 u32 u64 u8 usize",
    ),
    (
        Lang::Python,
        "as assert async await break ~case continue del elif else except finally for from if import ~match pass raise return try while with yield",
        "False None True and class def global in is lambda nonlocal not or self cls",
        "bool bytes dict float frozenset int list object set str tuple",
    ),
    (
        Lang::Dart,
        "assert await break case catch continue default do else finally for if in rethrow return switch throw try while yield",
        "abstract as async base class const covariant enum ~export extends extension external factory false final ~get implements import interface is late library mixin new null on operator part required sealed ~set static super this true typedef var with",
        "bool double dynamic int num void",
    ),
    (Lang::Json, "", "false null true", ""),
    (
        Lang::Js,
        "~as await break case catch continue default do else export finally for ~from if import in ~of return switch throw try while with yield",
        "~abstract async class const ~constructor debugger ~declare delete enum extends false function ~get implements infer instanceof interface ~is keyof let ~namespace new null ~override private protected public ~readonly ~satisfies ~set static super this true ~type typeof undefined var",
        "any bigint boolean never number string symbol unknown void",
    ),
];

impl Words {
    fn new(lang: Lang) -> Self {
        let mut list = Vec::new();
        for (_, control, keyword, types) in WORDS.iter().filter(|w| w.0 == lang) {
            for (words, token) in [(control, Token::Control), (keyword, Token::Keyword), (types, Token::Type)] {
                list.extend(words.split(' ').filter(|w| !w.is_empty()).map(|w| match w.strip_prefix('~') {
                    Some(w) => (w, token, true),
                    None => (w, token, false),
                }));
            }
        }
        list.sort_unstable_by_key(|w| w.0);
        let mut sizes = [0; 128];
        for (word, ..) in &list {
            sizes[word.as_bytes()[0] as usize] |= 1 << word.len();
        }
        Self { lang, list, sizes }
    }

    fn find(&self, word: &[u8]) -> Option<(Token, bool)> {
        let sizes = *self.sizes.get(word[0] as usize)?;
        if word.len() > 15 || sizes >> word.len() & 1 == 0 {
            return None;
        }
        let at = self.list.binary_search_by(|w| w.0.as_bytes().cmp(word)).ok()?;
        Some((self.list[at].1, self.list[at].2))
    }

    /// Texto com estas aspas pode continuar na linha de baixo?
    fn spans_lines(&self, quote: u8) -> bool {
        match self.lang {
            Lang::Go | Lang::Js => quote == b'`',
            Lang::Rust => quote == b'"',
            Lang::Php => true,
            _ => false,
        }
    }
}

pub struct Syntax {
    format: Format,
    /// A linguagem do arquivo, ou a de dentro do `<script>`.
    code: Words,
    php: Option<Words>,
}

/// Uma linha sendo lida. `at` anda até `end`, e cada mudança de cor vira um `Run`.
struct Scan<'a> {
    text: &'a [u8],
    at: usize,
    end: usize,
    base: usize,
    last: Option<Token>,
    runs: &'a mut Vec<Run>,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

/// Código curto de uma palavra, para comparar sem guardar o texto dela.
fn hash(word: &[u8]) -> u32 {
    word.iter().fold(0x811c_9dc5, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193))
}

impl Scan<'_> {
    /// Pinta até `to` e anda até lá.
    fn put(&mut self, token: Token, to: usize) {
        if self.last != Some(token) {
            self.runs.push(Run::new(self.base + self.at, token));
            self.last = Some(token);
        }
        self.at = to.min(self.end);
    }

    /// O byte na posição `i`, ou 0 depois do fim.
    fn get(&self, i: usize) -> u8 {
        if i < self.end { self.text[i] } else { 0 }
    }

    fn starts(&self, i: usize, s: &[u8]) -> bool {
        i <= self.end && self.text[i..self.end].starts_with(s)
    }

    /// Primeira posição a partir de `i` em que `f` não vale.
    fn skip(&self, i: usize, f: impl Fn(u8) -> bool) -> usize {
        let i = i.min(self.end);
        self.text[i..self.end].iter().position(|b| !f(*b)).map_or(self.end, |n| i + n)
    }

    fn find(&self, i: usize, s: &[u8]) -> Option<usize> {
        let i = i.min(self.end);
        self.text[i..self.end].windows(s.len()).position(|w| w.eq_ignore_ascii_case(s)).map(|n| i + n)
    }

    /// Fim do texto que começa antes de `i`: depois de `quote`, pulando o que vem com `\`.
    fn quoted(&self, mut i: usize, quote: u8) -> Option<usize> {
        while i < self.end {
            match self.text[i] {
                b'\\' => i += 1,
                b if b == quote => return Some(i + 1),
                _ => {}
            }
            i += 1;
        }
        None
    }
}

impl Syntax {
    /// O leitor deste arquivo, pela extensão. None se a linguagem não é conhecida.
    pub fn for_file(name: &str) -> Option<Self> {
        let (_, ext) = name.rsplit_once('.')?;
        let (format, lang) = match ext {
            "go" => (Format::Code, Lang::Go),
            "rs" => (Format::Code, Lang::Rust),
            "py" | "pyi" => (Format::Code, Lang::Python),
            "dart" => (Format::Code, Lang::Dart),
            "json" | "jsonc" => (Format::Code, Lang::Json),
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => (Format::Code, Lang::Js),
            "php" | "html" | "htm" | "vue" => (Format::Page, Lang::Js),
            "css" => (Format::Css { slashes: false }, Lang::Json),
            "scss" => (Format::Css { slashes: true }, Lang::Json),
            "yaml" | "yml" => (Format::Yaml, Lang::Json),
            _ => return None,
        };
        let php = matches!(format, Format::Page).then(|| Words::new(Lang::Php));
        Some(Self { format, code: Words::new(lang), php })
    }

    /// Lê uma linha, que começa em `base` no texto do arquivo, e junta as cores dela em `runs`.
    pub fn line(&self, s: &mut State, text: &str, base: usize, runs: &mut Vec<Run>) {
        if text.is_empty() {
            return;
        }
        let mut c = Scan { text: text.as_bytes(), at: 0, end: text.len(), base, last: None, runs };
        if text.len() > MAX_LINE {
            return c.put(Token::Plain, usize::MAX);
        }
        match self.format {
            Format::Code => code(&self.code, s, &mut c),
            Format::Css { slashes } => css(s, &mut c, slashes),
            Format::Page => self.page(s, &mut c),
            Format::Yaml => yaml(s, &mut c),
        }
    }

    /// HTML, com CSS, JavaScript e PHP dentro.
    fn page(&self, s: &mut State, c: &mut Scan) {
        let end = c.end;
        while c.at < end {
            if let (true, Some(php)) = (s.php, &self.php) {
                let close = c.find(c.at, b"?>");
                c.end = close.unwrap_or(end);
                code(php, s, c);
                (c.at, c.end) = (c.end, end);
                if close.is_some() {
                    c.put(Token::Keyword, c.at + 2);
                    (s.php, s.open) = (false, s.outside);
                }
                continue;
            }
            // tudo vai até o próximo `<?`, que abre o PHP em qualquer lugar da página
            let php = c.find(c.at, b"<?");
            if php == Some(c.at) {
                let word = c.skip(c.at + 2, |b| b.is_ascii_alphabetic() || b == b'=');
                c.put(Token::Keyword, word);
                (s.php, s.outside, s.open) = (true, s.open, Open::None);
                continue;
            }
            c.end = php.unwrap_or(end);
            self.markup(s, c);
            c.end = end;
        }
    }

    /// Um pedaço do HTML, sem PHP.
    fn markup(&self, s: &mut State, c: &mut Scan) {
        while c.at < c.end {
            let b = c.text[c.at];
            match s.page {
                Page::Comment => {
                    let close = c.find(c.at, b"-->").map(|i| i + 3);
                    c.put(Token::Comment, close.unwrap_or(c.end));
                    if close.is_some() {
                        s.page = Page::Text;
                    }
                }
                Page::Script | Page::Style => {
                    let script = s.page == Page::Script;
                    let (end, close) = (c.end, c.find(c.at, if script { b"</script" } else { b"</style" }));
                    c.end = close.unwrap_or(end);
                    if script { code(&self.code, s, c) } else { css(s, c, true) }
                    (c.at, c.end) = (c.end, end);
                    if close.is_some() {
                        *s = State::default();
                    }
                }
                Page::Text if b != b'<' => c.put(Token::Plain, c.skip(c.at, |b| b != b'<')),
                Page::Text if c.starts(c.at, b"<!--") => {
                    c.put(Token::Comment, c.at + 4);
                    s.page = Page::Comment;
                }
                Page::Text => {
                    let name = c.at + 1 + matches!(c.get(c.at + 1), b'/' | b'!') as usize;
                    let end = c.skip(name, |b| is_word(b) || matches!(b, b'-' | b':' | b'.'));
                    if end == name {
                        c.put(Token::Plain, c.at + 1); // um `<` solto no texto
                        continue;
                    }
                    let opens = name == c.at + 1;
                    let tag = c.text[name..end].to_ascii_lowercase();
                    c.put(Token::Faint, name);
                    c.put(Token::Keyword, end);
                    s.page = Page::Tag;
                    s.then = match &tag[..] {
                        b"script" if opens => Page::Script,
                        b"style" if opens => Page::Style,
                        _ => Page::Text,
                    };
                }
                Page::Tag if s.quote != 0 => {
                    let close = c.text[c.at..c.end].iter().position(|b| *b == s.quote).map(|n| c.at + n + 1);
                    c.put(Token::Text, close.unwrap_or(c.end));
                    if close.is_some() {
                        s.quote = 0;
                    }
                }
                Page::Tag => match b {
                    b'>' => {
                        c.put(Token::Faint, c.at + 1);
                        s.page = s.then;
                    }
                    b'/' => {
                        if c.get(c.at + 1) == b'>' {
                            s.then = Page::Text;
                        }
                        c.put(Token::Faint, c.at + 1);
                    }
                    b'"' | b'\'' => {
                        s.quote = b;
                        c.put(Token::Text, c.at + 1);
                    }
                    b if is_space(b) => c.at += 1,
                    b if is_word(b) || matches!(b, b'@' | b':' | b'#' | b'-') => {
                        let end = c.skip(c.at + 1, |b| is_word(b) || matches!(b, b'@' | b':' | b'#' | b'-' | b'.'));
                        c.put(Token::Variable, end);
                    }
                    _ => c.put(Token::Plain, c.at + 1),
                },
            }
        }
    }
}

/// O resto de um comentário ou texto que já estava aberto.
fn inside(w: &Words, s: &mut State, c: &mut Scan) {
    match s.open {
        Open::None => {}
        Open::Comment(mut depth) => {
            let mut i = c.at;
            while i < c.end {
                if c.starts(i, b"*/") {
                    i += 2;
                    depth -= 1;
                    if depth == 0 {
                        s.open = Open::None;
                        return c.put(Token::Comment, i);
                    }
                } else if w.lang == Lang::Rust && c.starts(i, b"/*") {
                    i += 2;
                    depth = depth.saturating_add(1);
                } else {
                    i += 1;
                }
            }
            s.open = Open::Comment(depth);
            c.put(Token::Comment, c.end);
        }
        Open::Quote(quote) => {
            let mut i = c.at;
            while i < c.end {
                match c.text[i] {
                    b'\\' if !(w.lang == Lang::Go && quote == b'`') => i += 1,
                    b if b == quote => {
                        s.open = Open::None;
                        return c.put(Token::Text, i + 1);
                    }
                    b'$' if quote == b'`' && w.lang == Lang::Js && c.get(i + 1) == b'{' && s.levels < 4 => {
                        if i > c.at {
                            c.put(Token::Text, i);
                        }
                        c.put(Token::Keyword, i + 2);
                        s.braces[s.levels as usize] = 0;
                        (s.levels, s.open) = (s.levels + 1, Open::None);
                        return;
                    }
                    _ => {}
                }
                i += 1;
            }
            c.put(Token::Text, c.end);
            if !w.spans_lines(quote) {
                s.open = Open::None;
            }
        }
        Open::Triple(quote) => {
            let mut i = c.at;
            while i < c.end && !c.starts(i, &[quote; 3]) {
                i += 1 + (c.text[i] == b'\\') as usize;
            }
            if i < c.end {
                s.open = Open::None;
            }
            c.put(Token::Text, i + 3);
        }
        Open::Raw(hashes) => {
            let n = hashes as usize;
            let close = (c.at..c.end).find(|&i| c.text[i] == b'"' && c.skip(i + 1, |b| b == b'#') > i + n);
            if close.is_some() {
                s.open = Open::None;
            }
            c.put(Token::Text, close.map_or(c.end, |i| i + 1 + n));
        }
        Open::Here(word) => {
            let start = c.skip(c.at, is_space);
            let end = c.skip(start, is_word);
            if end > start && hash(&c.text[start..end]) == word {
                s.open = Open::None;
                return c.put(Token::Keyword, end);
            }
            c.put(Token::Text, c.end);
        }
    }
}

/// Go, PHP, Rust, Python, Dart, JSON e JavaScript.
fn code(w: &Words, s: &mut State, c: &mut Scan) {
    use Lang::*;
    // a palavra de antes decide a cor do nome: `fn nome`, `class Nome`, `.nome`
    let (mut naming, mut member) = (None, false);
    // aqui uma `/` abriria uma expressão regular, e não uma divisão
    let mut regex = true;
    while c.at < c.end {
        if s.open != Open::None {
            inside(w, s, c);
            (naming, member, regex) = (None, false, false);
            continue;
        }
        let (at, b) = (c.at, c.text[c.at]);
        let next = c.get(at + 1);
        match b {
            _ if is_space(b) => {
                c.at += 1;
                continue;
            }
            b'/' if next == b'/' && w.lang != Python => return c.put(Token::Comment, c.end),
            b'/' if next == b'*' && w.lang != Python => {
                s.open = Open::Comment(1);
                c.put(Token::Comment, at + 2);
                continue;
            }
            b'#' if w.lang == Python || w.lang == Php && next != b'[' => return c.put(Token::Comment, c.end),
            b'/' if w.lang == Js && regex => {
                if let Some(end) = regex_end(c) {
                    c.put(Token::Text, end);
                    regex = false;
                    continue;
                }
            }
            b'\'' if w.lang == Rust => {
                // `'a'` é uma letra, `'a` é um lifetime
                let letter = c.skip(at + 2, |b| b & 0xC0 == 0x80);
                let (token, end) = match next {
                    b'\\' => (Token::Text, c.quoted(at + 1, b'\'').unwrap_or(c.end)),
                    _ if c.get(letter) == b'\'' => (Token::Text, letter + 1),
                    _ => (Token::Keyword, c.skip(at + 1, is_word)),
                };
                c.put(token, end);
                continue;
            }
            b'"' if w.lang == Json => {
                let end = c.quoted(at + 1, b'"').unwrap_or(c.end);
                let key = c.get(c.skip(end, is_space)) == b':';
                c.put(if key { Token::Variable } else { Token::Text }, end);
                continue;
            }
            b'"' | b'\'' | b'`' => {
                let triple = matches!(w.lang, Python | Dart) && c.starts(at, &[b; 3]);
                s.open = if triple { Open::Triple(b) } else { Open::Quote(b) };
                c.put(Token::Text, at + if triple { 3 } else { 1 });
                if c.at == c.end && !triple && !w.spans_lines(b) {
                    s.open = Open::None;
                }
                continue;
            }
            b'<' if w.lang == Php && c.starts(at, b"<<<") => {
                let start = c.skip(at + 3, |b| is_space(b) || matches!(b, b'"' | b'\''));
                let end = c.skip(start, is_word);
                if end > start {
                    s.open = Open::Here(hash(&c.text[start..end]));
                    return c.put(Token::Keyword, c.end);
                }
            }
            b'0'..=b'9' => {
                let mut end = c.skip(at, is_word);
                while c.get(end) == b'.' && c.get(end + 1).is_ascii_digit() {
                    end = c.skip(end + 1, is_word);
                }
                c.put(Token::Number, end);
                (naming, member, regex) = (None, false, false);
                continue;
            }
            b'@' if matches!(w.lang, Python | Dart | Js) && is_word(next) => {
                c.put(Token::Function, c.skip(at + 1, |b| is_word(b) || b == b'.'));
                continue;
            }
            _ if is_word(b) || b == b'$' => {
                let mut end = c.skip(at + 1, |b| is_word(b) || b == b'$');
                let word = &c.text[at..end];
                let after = c.get(end);
                if w.lang == Rust && matches!(word, b"r" | b"br" | b"cr") {
                    let quote = c.skip(end, |b| b == b'#');
                    if c.get(quote) == b'"' {
                        s.open = Open::Raw((quote - end) as u8);
                        c.put(Token::Text, quote + 1);
                        continue;
                    }
                }
                if matches!(after, b'"' | b'\'') && word.len() <= 2 && matches!(w.lang, Python | Dart | Rust) {
                    c.put(Token::Keyword, end); // f"", r'', b""
                    continue;
                }
                let known = w.find(word).filter(|&(_, soft)| {
                    let next = c.get(c.skip(end, is_space));
                    !soft || is_word(next) || matches!(next, b'"' | b'\'' | b'{' | b'*' | b'[' | b'$')
                });
                let call = after == b'(' || w.lang == Rust && c.starts(end, b"::<");
                let token = match known {
                    _ if b == b'$' && w.lang == Php => Token::Variable,
                    _ if member => if call { Token::Function } else { Token::Variable },
                    Some((token, _)) => token,
                    None if naming.is_some() => naming.unwrap_or(Token::Plain),
                    None if w.lang == Rust && after == b'!' && c.get(end + 1) != b'=' => {
                        end += 1;
                        Token::Function
                    }
                    // Nome assim é um tipo, NOME_ASSIM é uma constante
                    None if b.is_ascii_uppercase() && (word.len() == 1 || word.iter().any(u8::is_ascii_lowercase)) => {
                        if call && w.lang == Go { Token::Function } else { Token::Type }
                    }
                    None => if call { Token::Function } else { Token::Variable },
                };
                (naming, member, regex) = (None, false, false);
                if matches!(token, Token::Keyword | Token::Control) {
                    naming = match word {
                        b"fn" | b"func" | b"def" | b"function" => Some(Token::Function),
                        b"class" | b"struct" | b"interface" | b"enum" | b"type" | b"trait" | b"impl" | b"new"
                        | b"extends" | b"implements" | b"mixin" | b"typedef" => Some(Token::Type),
                        _ => None,
                    };
                    regex = true;
                }
                c.put(token, end);
                continue;
            }
            b'{' if s.levels > 0 => {
                let open = &mut s.braces[s.levels as usize - 1];
                *open = open.saturating_add(1);
            }
            b'}' if s.levels > 0 => {
                let open = &mut s.braces[s.levels as usize - 1];
                if *open == 0 {
                    (s.levels, s.open) = (s.levels - 1, Open::Quote(b'`'));
                    c.put(Token::Keyword, at + 1);
                    continue;
                }
                *open -= 1;
            }
            _ => {}
        }
        // pontuação
        let before = if at > 0 { c.text[at - 1] } else { 0 };
        member = match w.lang {
            Php => b == b'>' && before == b'-',
            _ => b == b'.' && before != b'.',
        };
        regex = !matches!(b, b')' | b']' | b'}' | b'<') && (b != b'>' || before == b'=');
        naming = None;
        c.put(Token::Plain, at + 1);
    }
}

/// Onde termina a expressão regular que começa aqui, se ela fecha nesta linha.
fn regex_end(c: &Scan) -> Option<usize> {
    let (mut i, mut set) = (c.at + 1, false);
    while i < c.end {
        match c.text[i] {
            b'\\' => i += 1,
            b'[' => set = true,
            b']' => set = false,
            b'/' if !set => return Some(c.skip(i + 1, |b| b.is_ascii_alphabetic())),
            _ => {}
        }
        i += 1;
    }
    None
}

/// `slashes`: `//` também é comentário, como no SCSS.
fn css(s: &mut State, c: &mut Scan, slashes: bool) {
    let name = |b: u8| is_word(b) || b == b'-';
    // seletor ou propriedade? Se a linha abre uma chave antes de um `;`, é seletor
    let brace = |c: &Scan, i: usize| {
        let i = c.skip(i, |b| !matches!(b, b'{' | b';' | b'}'));
        c.get(i) == b'{'
    };
    let mut selector = brace(c, c.at);
    while c.at < c.end {
        if let Open::Comment(_) = s.open {
            let close = c.find(c.at, b"*/").map(|i| i + 2);
            c.put(Token::Comment, close.unwrap_or(c.end));
            if close.is_some() {
                s.open = Open::None;
            }
            continue;
        }
        let (at, b) = (c.at, c.text[c.at]);
        let next = c.get(at + 1);
        match b {
            _ if is_space(b) => c.at += 1,
            b'/' if next == b'*' => {
                s.open = Open::Comment(1);
                c.put(Token::Comment, at + 2);
            }
            b'/' if next == b'/' && slashes => c.put(Token::Comment, c.end),
            b'"' | b'\'' => c.put(Token::Text, c.quoted(at + 1, b).unwrap_or(c.end)),
            b'@' => {
                c.put(Token::Control, c.skip(at + 1, name));
                if c.at < c.end && !matches!(c.text[c.at], b'{' | b';') {
                    c.put(Token::Variable, c.skip(c.at, |b| !matches!(b, b'{' | b';')));
                }
            }
            b'{' | b'}' | b';' => {
                match b {
                    b'{' => s.depth += 1,
                    b'}' => s.depth = s.depth.saturating_sub(1),
                    _ => {}
                }
                s.value = false;
                c.put(Token::Plain, at + 1);
                selector = brace(c, c.at);
            }
            b':' if !s.value => {
                let variable = c.last == Some(Token::Variable); // `$cor: red` fora das chaves
                s.value = !selector && (s.depth > 0 || variable);
                c.put(if s.value { Token::Plain } else { Token::Function }, at + 1);
            }
            b'!' if s.value => c.put(Token::Keyword, c.skip(at + 1, name)),
            b'#' if s.value => c.put(Token::Text, c.skip(at + 1, name)),
            b'$' => c.put(Token::Variable, c.skip(at + 1, name)),
            b'0'..=b'9' if s.value => c.put(Token::Number, c.skip(at, |b| is_word(b) || matches!(b, b'.' | b'%'))),
            b'-' | b'.' if s.value && (next.is_ascii_digit() || next == b'.') => {
                c.put(Token::Number, c.skip(at + 1, |b| is_word(b) || matches!(b, b'.' | b'%')));
            }
            _ if name(b) => {
                let end = c.skip(at, name);
                let token = match () {
                    _ if s.value && c.get(end) == b'(' => Token::Function,
                    _ if c.starts(at, b"--") => Token::Variable,
                    _ if s.value => Token::Text,
                    _ if selector || s.depth == 0 => Token::Function,
                    _ => Token::Variable,
                };
                let url = token == Token::Function && &c.text[at..end] == b"url" && !matches!(c.get(end + 1), b'"' | b'\'');
                c.put(token, end);
                if url {
                    c.put(Token::Plain, end + 1);
                    c.put(Token::Text, c.skip(end + 1, |b| b != b')'));
                }
            }
            _ => c.put(if s.value || s.depth > 0 && !selector { Token::Plain } else { Token::Function }, at + 1),
        }
    }
}

fn yaml(s: &mut State, c: &mut Scan) {
    let indent = c.skip(0, |b| b == b' ');
    if let Some(parent) = s.block {
        if indent == c.end || indent > parent as usize {
            return c.put(Token::Text, c.end);
        }
        s.block = None;
    }
    c.at = indent;
    if c.starts(0, b"---") || c.starts(0, b"...") {
        c.put(Token::Control, 3);
    }
    // `- ` de uma lista, quantos houver. O recuo do bloco conta da chave, ou do último `-`
    let mut parent = indent;
    while c.get(c.at) == b'-' && matches!(c.get(c.at + 1), b' ' | 0) {
        parent = c.at;
        c.put(Token::Plain, c.at + 1);
        c.at = c.skip(c.at, is_space);
    }
    // a chave termina no primeiro `:` seguido de espaço
    let quote = matches!(c.get(c.at), b'"' | b'\'').then(|| c.quoted(c.at + 1, c.text[c.at])).flatten();
    let ends = |i: &usize| c.text[*i] == b':' && matches!(c.get(i + 1), b' ' | b'\t' | 0);
    let key = match (quote, c.get(c.at)) {
        (Some(end), _) => Some(end).filter(|i| *i < c.end && ends(i)),
        (None, b'#' | b'{' | b'[' | b'"' | b'\'') => None,
        _ => (c.at..c.end).take_while(|&i| !(c.text[i] == b'#' && i > c.at && is_space(c.text[i - 1]))).find(ends),
    };
    if let Some(end) = key {
        parent = c.at;
        c.put(Token::Keyword, end);
        c.put(Token::Plain, end + 1);
    }
    while c.at < c.end {
        let (at, b) = (c.at, c.text[c.at]);
        match b {
            _ if is_space(b) => c.at += 1,
            b'#' if at == 0 || is_space(c.text[at - 1]) => c.put(Token::Comment, c.end),
            b'"' | b'\'' => c.put(Token::Text, c.quoted(at + 1, b).unwrap_or(c.end)),
            b'[' | b']' | b'{' | b'}' | b',' => c.put(Token::Plain, at + 1),
            b':' if matches!(c.get(at + 1), b' ' | 0) => c.put(Token::Plain, at + 1),
            b'&' | b'*' | b'!' => c.put(Token::Type, c.skip(at + 1, |b| !is_space(b) && b != b',')),
            b'|' | b'>' if c.skip(at + 1, |b| matches!(b, b'+' | b'-' | b'0'..=b'9')) == c.end => {
                s.block = Some(parent as u16);
                c.put(Token::Control, c.end);
            }
            _ => {
                // o valor vai até um comentário, ou até uma vírgula ou colchete se está numa lista
                let list = c.text[..at].iter().any(|b| matches!(b, b'[' | b'{'));
                let mut end = at + 1;
                while end < c.end
                    && !(c.text[end] == b'#' && is_space(c.text[end - 1]))
                    && !(list && matches!(c.text[end], b',' | b']' | b'}'))
                {
                    if list && c.text[end] == b':' && matches!(c.get(end + 1), b' ') {
                        break;
                    }
                    end += 1;
                }
                let value = c.text[at..end].trim_ascii_end();
                let number = value.iter().any(u8::is_ascii_digit)
                    && value.iter().enumerate().all(|(i, b)| b.is_ascii_digit() || *b == b'.' || i == 0 && *b == b'-');
                let token = match value {
                    _ if number => Token::Number,
                    b"true" | b"false" | b"null" | b"~" | b"yes" | b"no" | b"on" | b"off" => Token::Keyword,
                    _ if c.get(end) == b':' => Token::Keyword,
                    _ => Token::Text,
                };
                c.put(token, end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada pedaço com a letra da cor dele: `K:fn F:nome`.
    fn read(name: &str, text: &str) -> String {
        let syntax = Syntax::for_file(name).unwrap();
        let (mut state, mut runs, mut base) = (State::default(), Vec::new(), 0);
        let mut out = Vec::new();
        for line in text.split('\n') {
            let first = runs.len();
            syntax.line(&mut state, line, base, &mut runs);
            for (i, run) in runs.iter().enumerate().skip(first) {
                let end = runs.get(i + 1).map_or(base + line.len(), |r| r.at() as usize);
                let piece = text[run.at() as usize..end].trim();
                out.push(format!("{}:{piece}", ["P", "K", "C", "F", "T", "N", "#", "Y", "V", "<"][run.token()]));
            }
            base += line.len() + 1;
        }
        out.join(" ")
    }

    #[test]
    fn go() {
        assert_eq!(
            read("a.go", "func (s *Srv) Soma(p Pedido) error { // oi\n\treturn http.Get(\"a\\\"b\", 1.5)"),
            r#"K:func P:( V:s P:* Y:Srv P:) F:Soma P:( V:p Y:Pedido P:) Y:error P:{ #:// oi C:return V:http P:. F:Get P:( T:"a\"b" P:, N:1.5 P:)"#
        );
        assert_eq!(
            read("a.go", "x := `um\ndois\\` + y /* a\nb */ z"),
            r"V:x P::= T:`um T:dois\` P:+ V:y #:/* a #:b */ V:z"
        );
    }

    #[test]
    fn php_dentro_do_html() {
        assert_eq!(
            read("a.php", "<p class=\"x <?= $n->total() ?> y\">oi</p>"),
            r#"<:< K:p V:class P:= T:"x K:<?= V:$n P:-> F:total P:() K:?> T:y" <:> P:oi <:</ K:p <:>"#
        );
        assert_eq!(
            read("a.php", "<?php\n# um\n$a = <<<FIM\n if \"x\nFIM;\nclass Frete extends Base {}\n'dois\nif' . Foo::bar(NULL_X)"),
            "K:<?php #:# um V:$a P:= K:<<<FIM T:if \"x K:FIM P:; K:class Y:Frete K:extends Y:Base P:{} \
             T:'dois T:if' P:. Y:Foo P::: F:bar P:( V:NULL_X P:)"
        );
    }

    #[test]
    fn rust() {
        assert_eq!(
            read("a.rs", "impl<'a> Faixa<'a> {\n fn ok(c: char) -> bool { c == '\\'' || c == 'é' } /* a /* b */\n c */ x"),
            "K:impl P:< K:'a P:> Y:Faixa P:< K:'a P:> { K:fn F:ok P:( V:c P:: Y:char P:) -> Y:bool P:{ V:c P:== T:'\\'' \
             P:|| V:c P:== T:'é' P:} #:/* a /* b */ #:c */ V:x"
        );
        assert_eq!(
            read("a.rs", "let s = r#\"a\"\nb\"#; println!(\"{}\", 0..5)"),
            r##"K:let V:s P:= T:r#"a" T:b"# P:; F:println! P:( T:"{}" P:, N:0 P:.. N:5 P:)"##
        );
    }

    #[test]
    fn python() {
        assert_eq!(
            read("a.py", "@app.get(\"/\")\nclass A:\n  \"\"\"um\n  dois\"\"\"\n  def type(self, n=1): return f'{n}' # fim"),
            "F:@app.get P:( T:\"/\" P:) K:class Y:A P:: T:\"\"\"um T:dois\"\"\" K:def F:type P:( K:self P:, V:n P:= N:1 P:): \
             C:return K:f T:'{n}' #:# fim"
        );
        assert_eq!(read("a.py", "match = 7 // 2"), "V:match P:= N:7 P:// N:2");
    }

    #[test]
    fn dart_e_json() {
        assert_eq!(
            read("a.dart", "class A extends B {\n @override\n final int x = '$y'.length;\n'''a\nb''' }"),
            "K:class Y:A K:extends Y:B P:{ F:@override K:final Y:int V:x P:= T:'$y' P:. V:length P:; T:'''a T:b''' P:}"
        );
        assert_eq!(read("a.json", "{ \"a\": [\"b\", 1, true] }"), r#"P:{ V:"a" P:: [ T:"b" P:, N:1 P:, K:true P:] }"#);
    }

    #[test]
    fn javascript() {
        assert_eq!(
            read("a.ts", "const x = `a ${f({ b: `${c}` })} d\ne` as string"),
            "K:const V:x P:= T:`a K:${ F:f P:({ V:b P:: T:` K:${ V:c K:} T:` P:}) K:} T:d T:e` C:as Y:string"
        );
        assert_eq!(
            read("a.js", "import { type } from './a'; s.replace(/[/`]\\//g, a / b)"),
            r"C:import P:{ V:type P:} C:from T:'./a' P:; V:s P:. F:replace P:( T:/[/`]\//g P:, V:a P:/ V:b P:)"
        );
        assert_eq!(read("a.tsx", "<a>{x}</a>"), "P:< V:a P:>{ V:x P:}</ V:a P:>");
    }

    #[test]
    fn css_e_scss() {
        assert_eq!(
            read("a.css", "/* a\nb */ .x:hover, a { color: #fff; margin: -1.5rem var(--y) !important }\n@media (min-width: 9px) {"),
            "#:/* a #:b */ F:.x:hover, a P:{ V:color P:: T:#fff P:; V:margin P:: N:-1.5rem F:var P:( V:--y P:) K:!important P:} \
             C:@media V:(min-width: 9px) P:{"
        );
        assert_eq!(
            read("a.scss", "$cor: red; // x\n.a {\n  &:hover { b: url(http://x;y) }"),
            "V:$cor P:: T:red P:; #:// x F:.a P:{ F:&:hover P:{ V:b P:: F:url P:( T:http://x;y P:) }"
        );
    }

    #[test]
    fn html_e_vue() {
        assert_eq!(
            read("a.html", "<!-- a\nb --><script type=\"module\">\nconst a = 1\n</script><b\n id='x\ny'/> a < b"),
            "#:<!-- a #:b --> <:< K:script V:type P:= T:\"module\" <:> K:const V:a P:= N:1 <:</ K:script <:>< K:b \
             V:id P:= T:'x T:y' <:/> P:a < b"
        );
        assert_eq!(
            read("a.vue", "<style>\n.a { b: 1px }\n</style>"),
            "<:< K:style <:> F:.a P:{ V:b P:: N:1px P:} <:</ K:style <:>"
        );
    }

    #[test]
    fn yaml() {
        assert_eq!(
            read("a.yml", "---\non:\n  - run: |\n      echo \"a: b\"\n\n      # x\n    n: -1.5 # fim\n  - http://a:80/#b\nx: { a: true, b: [c d, 2] }"),
            "C:--- K:on P:: P:- K:run P:: C:| T:echo \"a: b\" T:# x K:n P:: N:-1.5 #:# fim P:- T:http://a:80/#b \
             K:x P:: { K:a P:: K:true P:, K:b P:: [ T:c d P:, N:2 P:] }"
        );
    }

    #[test]
    fn nunca_trava_nem_quebra() {
        // todo começo de um texto cheio de aspas e sinais, em todas as linguagens
        let text = "é'\"`${}<?php /*{\n*/ ?><script>`${'\\\n</script><!--\n--><a b=\"\n\"/>r#\"<<<A\n'''\"\"\"\n|:>- &a *b !c [#, {:\n@x $y /[/]/ 1.2.é";
        for ext in "go rs py dart json ts php vue css scss yaml".split(' ') {
            for end in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
                read(&format!("a.{ext}"), &text[..end]);
            }
        }
        assert!(Syntax::for_file("LICENSE").is_none() && Syntax::for_file("a.lock").is_none());
        let mut runs = Vec::new();
        Syntax::for_file("a.js").unwrap().line(&mut State::default(), &"`".repeat(MAX_LINE + 1), 0, &mut runs);
        assert_eq!(runs.len(), 1);
    }
}
