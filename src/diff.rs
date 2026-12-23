//! O painel do git diff: a lista do que mudou desde o último commit e, embaixo, o arquivo escolhido
//! inteiro, com as mudanças no lugar delas.
//!
//! O git, as cores e a comparação das linhas ficam numa thread, então a digitação nunca espera por
//! eles. Só o arquivo escolhido fica na memória, e na tela só as linhas visíveis são tratadas.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

use crate::config::{self, Config};
use crate::letters::{put, row_mut};
use crate::syntax::{Run, State, Syntax, TOKENS};
use crate::term::in_word;
use crate::theme::{Theme, mix};
use crate::words::{Compare, Exact};

/// Teto do que é lido de um arquivo, para um arquivo gigante não encher a memória.
const MAX_BYTES: usize = 4 << 20;
/// Arquivo novo maior que isso aparece na lista sem a contagem de linhas.
const MAX_COUNT: u64 = 1 << 20;
const MAX_NEW_FILES: usize = 500;
/// Quantos repositórios comparar para achar o que mudou por último.
const MAX_REPOS: usize = 40;
const NO_REPO: &str = "esta pasta não é um repositório git";
/// Arquivo maior que isso aparece sem as cores do código.
const MAX_COLORS: usize = 1 << 20;
/// Linhas em volta de cada mudança: tantas que o git devolve o arquivo inteiro.
const WHOLE_FILE: &str = "-U10000000";
/// Commit vazio do git: base do diff num repositório que ainda não tem commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Espera entre leituras: curta quando o harness está escrevendo, longa quando está parado.
const ACTIVE: Duration = Duration::from_secs(1);
const IDLE: Duration = Duration::from_secs(5);
/// Uma linha de código ocupa no máximo isto na tela.
const MAX_WRAP: u16 = 12;
/// Largura mínima do painel para pôr o arquivo antigo ao lado do novo.
pub const SIDE: u16 = 70;
/// No lado a lado, a linha que falta daquele lado.
const NONE: u32 = u32::MAX;
/// Nome da thread que lê o git.
pub const THREAD: &str = "diff";
/// Linhas por passo da roda do mouse.
const STEP: isize = 3;
/// Linhas mostradas antes da primeira mudança ao abrir um arquivo.
const BEFORE: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Same,
    Added,
    Removed,
}

/// Uma linha do arquivo. O texto é `text[start..end]`, e `old` e `new` são os números dela.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Row {
    kind: Kind,
    old: u32,
    new: u32,
    start: u32,
    end: u32,
}

/// Um arquivo da lista.
#[derive(Clone, PartialEq, Debug)]
struct FileInfo {
    name: String,
    /// Nome antigo, se foi renomeado.
    old: Option<String>,
    /// O git ainda não acompanha.
    new: bool,
    /// Linhas novas e removidas. None em arquivo binário ou grande demais para contar.
    lines: Option<(usize, usize)>,
}

/// O arquivo escolhido, inteiro.
#[derive(Default)]
struct Doc {
    name: String,
    text: String,
    rows: Vec<Row>,
    /// Por que não há texto. Ex.: arquivo binário.
    note: Option<&'static str>,
    /// Resumo do que foi lido: se não mudou, nada é refeito.
    stamp: u64,
    /// Onde começa cada cor do código. Vazio se a linguagem não é conhecida.
    runs: Vec<Run>,
    /// Linhas antigas e novas que são a mesma linha, e o que mudou nelas.
    pairs: Vec<(u32, u32)>,
    exact: Vec<Exact>,
    /// Todas as linhas são do mesmo tipo. Ex.: arquivo novo.
    uniform: bool,
}

impl Doc {
    fn note(note: &'static str) -> Self {
        Self { note: Some(note), ..Self::default() }
    }

    /// Um arquivo em que todas as linhas são deste tipo.
    fn whole(text: String, kind: Kind) -> Self {
        let mut rows = Vec::new();
        let mut start = 0;
        for (n, full) in text.split_inclusive('\n').enumerate() {
            let line = full.trim_end_matches('\n').trim_end_matches('\r');
            let num = n as u32 + 1;
            rows.push(Row { kind, old: num, new: num, start: start as u32, end: (start + line.len()) as u32 });
            start += full.len();
        }
        Self { text, rows, ..Self::default() }
    }

    fn text(&self, row: &Row) -> &str {
        &self.text[row.start as usize..row.end as usize]
    }

    fn first_change(&self) -> usize {
        self.rows.iter().position(|r| r.kind != Kind::Same).unwrap_or(0)
    }

    /// Acha as cores do código e o que mudou dentro de cada linha.
    fn study(&mut self) {
        self.uniform = self.rows.iter().all(|r| r.kind == self.rows[0].kind);
        self.color();
        let mut compare = Compare::default();
        let mut i = 0;
        while i < self.rows.len() {
            let (old, new) = self.block(i);
            i = new.end.max(i + 1);
            compare.block(old, new, |i| (self.rows[i].start, self.text(&self.rows[i])));
        }
        (self.pairs, self.exact) = (compare.pairs, compare.exact);
        self.text.shrink_to_fit();
        self.rows.shrink_to_fit();
        self.runs.shrink_to_fit();
        self.pairs.shrink_to_fit();
        self.exact.shrink_to_fit();
    }

    /// O bloco de mudança que começa na linha `i`: as antigas e, depois, as novas.
    fn block(&self, i: usize) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let end = |i: usize, kind| i + self.rows[i..].iter().take_while(|r| r.kind == kind).count();
        let old = i..end(i, Kind::Removed);
        let new = old.end..end(old.end, Kind::Added);
        (old, new)
    }

    /// O texto antigo e o novo são lidos separados: um comentário aberto só no novo não pinta o antigo.
    fn color(&mut self) {
        let Some(syntax) = Syntax::for_file(&self.name).filter(|_| self.text.len() <= MAX_COLORS) else { return };
        let (mut old, mut new) = (State::default(), State::default());
        for row in &self.rows {
            let (line, start) = (&self.text[row.start as usize..row.end as usize], row.start as usize);
            match row.kind {
                Kind::Removed => syntax.line(&mut old, line, start, &mut self.runs),
                Kind::Added => syntax.line(&mut new, line, start, &mut self.runs),
                Kind::Same => {
                    let equal = old == new;
                    syntax.line(&mut new, line, start, &mut self.runs);
                    if equal {
                        old = new;
                    } else {
                        let n = self.runs.len();
                        syntax.line(&mut old, line, start, &mut self.runs);
                        self.runs.truncate(n); // só interessa o que ficou aberto
                    }
                }
            }
        }
    }

    /// As linhas lado a lado: (antiga, nova), com `NONE` onde um lado não tem linha.
    fn side_by_side(&self) -> Vec<(u32, u32)> {
        let mut out = Vec::with_capacity(self.rows.len());
        let mut pairs = self.pairs.iter().copied().peekable();
        let mut i = 0;
        while i < self.rows.len() {
            if self.rows[i].kind == Kind::Same {
                out.push((i as u32, i as u32));
                i += 1;
                continue;
            }
            let (old, new) = self.block(i);
            let (mut a, mut b) = (old.start as u32, new.start as u32);
            loop {
                // até o próximo par, o que sobrou dos dois lados fica junto
                let pair = pairs.next_if(|p| (p.0 as usize) < old.end);
                let (to_a, to_b) = pair.unwrap_or((old.end as u32, new.end as u32));
                while a < to_a || b < to_b {
                    out.push((if a < to_a { a } else { NONE }, if b < to_b { b } else { NONE }));
                    (a, b) = ((a + 1).min(to_a), (b + 1).min(to_b));
                }
                if pair.is_none() {
                    break;
                }
                out.push((a, b));
                (a, b) = (a + 1, b + 1);
            }
            i = new.end;
        }
        out
    }
}

// ---- leitura ----

/// Pedido para a thread do git. Sem `list`, lê só o arquivo.
struct Ask {
    id: u64,
    list: bool,
    file: Option<String>,
    /// Resumo do que já está na tela.
    have: u64,
}

struct Answer {
    id: u64,
    /// De onde o diff veio: a pasta pedida, ou um repositório dentro dela.
    dir: PathBuf,
    list: Option<Result<List, String>>,
    /// None se o arquivo não mudou.
    doc: Option<Doc>,
    took: Duration,
}

#[derive(Clone, Default, PartialEq, Debug)]
struct List {
    files: Vec<FileInfo>,
    /// Há mais arquivos novos do que cabem na lista.
    cut: bool,
}

struct Reader {
    dir: PathBuf,
    /// Já procurou repositórios dentro da pasta. É só uma vez, ao abrir.
    looked: bool,
    base: &'static str,
    list: List,
    /// Linhas dos arquivos novos, para não reler os que não mudaram: (alterado em, tamanho, linhas).
    counts: HashMap<String, (Option<SystemTime>, u64, Option<usize>)>,
}

/// Roda o git sem travar o índice, para não atrapalhar os comandos do harness. O motivo de um erro só
/// vem no `rev-parse`: um `diff` com milhares de avisos encheria o canal de erros e nunca terminaria.
fn git(dir: &Path, args: &[&str]) -> io::Result<(Vec<u8>, bool, String)> {
    let mut child = Command::new("git")
        .args(["--no-optional-locks", "--literal-pathspecs", "-c", "core.quotePath=false"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if args[0] == "rev-parse" { Stdio::piped() } else { Stdio::null() })
        .spawn()?;
    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout.take(MAX_BYTES as u64).read_to_end(&mut out)?;
    }
    if out.len() >= MAX_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return Ok((out, true, String::new()));
    }
    let done = child.wait_with_output()?;
    let err = String::from_utf8_lossy(&done.stderr).lines().next().unwrap_or_default().to_string();
    Ok((out, done.status.success(), err))
}

const DIFF: [&str; 7] =
    ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--relative", "--ignore-submodules=dirty", "-M"];

/// `10\t2\tnome\0`, ou `10\t2\t\0antigo\0novo\0` se foi renomeado. Em binário, os números são `-`.
fn parse_list(out: &[u8]) -> Vec<FileInfo> {
    let mut fields = out.split(|b| *b == 0).map(|f| String::from_utf8_lossy(f).into_owned());
    let mut files = Vec::new();
    while let Some(field) = fields.next() {
        let mut parts = field.splitn(3, '\t');
        let (Some(added), Some(removed), Some(name)) = (parts.next(), parts.next(), parts.next()) else { break };
        let lines = added.parse().ok().zip(removed.parse().ok());
        let (old, name) = match name.is_empty() {
            true => (fields.next(), fields.next().unwrap_or_default()),
            false => (None, name.to_string()),
        };
        files.push(FileInfo { name, old, new: false, lines });
    }
    files
}

/// `@@ -36,8 +36,15 @@`: (linha antiga, quantas, linha nova, quantas).
fn hunk(line: &str) -> Option<(u32, u32, u32, u32)> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let range = |s: &str| -> Option<(u32, u32)> {
        let (start, n) = s.split_once(',').unwrap_or((s, "1"));
        Some((start.parse().ok()?, n.parse().ok()?))
    };
    let (old, n_old) = range(parts.next()?)?;
    let (new, n_new) = range(parts.next()?.strip_prefix('+')?)?;
    Some((old, n_old, new, n_new))
}

/// O diff de um arquivo, com o arquivo inteiro em volta das mudanças.
fn parse(text: String) -> Doc {
    let mut doc = Doc::default();
    // linhas que faltam no trecho atual: é o que separa código de cabeçalho
    let (mut old, mut left_old, mut new, mut left_new) = (0, 0u32, 0, 0u32);
    let mut pos = 0;
    for full in text.split_inclusive('\n') {
        let start = pos;
        pos += full.len();
        let line = full.trim_end_matches('\n').trim_end_matches('\r');
        if left_old == 0 && left_new == 0 {
            if let Some(h) = hunk(line) {
                (old, left_old, new, left_new) = h;
            } else if line.starts_with("Binary files") {
                doc.note = Some("arquivo binário");
            }
            continue;
        }
        let kind = match line.as_bytes().first() {
            Some(b'\\') => continue, // "No newline at end of file"
            Some(b'+') => Kind::Added,
            Some(b'-') => Kind::Removed,
            _ => Kind::Same,
        };
        let row = Row { kind, old, new, start: 0, end: 0 };
        if kind != Kind::Added {
            (old, left_old) = (old + 1, left_old.saturating_sub(1));
        }
        if kind != Kind::Removed {
            (new, left_new) = (new + 1, left_new.saturating_sub(1));
        }
        let end = (start + line.len()) as u32;
        doc.rows.push(Row { start: (start as u32 + 1).min(end), end, ..row });
    }
    doc.text = text;
    doc
}

/// O arquivo como está no disco, ou por que ele não pode aparecer.
fn from_disk(path: &Path) -> Result<Vec<u8>, &'static str> {
    // só arquivo comum: abrir um link ou um canal poderia travar
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("não é um arquivo de texto");
    }
    let mut data = Vec::new();
    if File::open(path).and_then(|f| f.take(MAX_BYTES as u64).read_to_end(&mut data)).is_err() {
        return Err("não consegui ler o arquivo");
    }
    if is_binary(&data) { Err("arquivo binário") } else { Ok(data) }
}

fn to_text(data: Vec<u8>) -> String {
    String::from_utf8(data).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(8192)].contains(&0)
}

/// Quando algo mudou por último em `dir`: (tem mudança sem commit, a hora dela ou a do último uso).
fn last_change(dir: &Path) -> (bool, Option<SystemTime>) {
    let when = |path: PathBuf| fs::symlink_metadata(path).and_then(|m| m.modified()).ok();
    let list = |args: &[&str]| git(dir, args).map(|(out, _, _)| out).unwrap_or_default();
    let changed = list(&[&DIFF[..], &["--name-only", "-z", "HEAD", "--"]].concat());
    let new = list(&["ls-files", "--others", "--exclude-standard", "-z"]);
    let names = changed.split(|b| *b == 0).chain(new.split(|b| *b == 0)).filter(|n| !n.is_empty());
    match names.filter_map(|n| when(dir.join(String::from_utf8_lossy(n).as_ref()))).max() {
        Some(last) => (true, Some(last)),
        None => (false, when(dir.join(".git/logs/HEAD")).or_else(|| when(dir.join(".git")))),
    }
}

/// O repositório dentro de `dir` que mudou por último.
fn busiest(dir: &Path) -> Option<PathBuf> {
    // ponytail: um por um. Se ficar lento com muitos repositórios grandes, comparar em paralelo
    let hidden = |name: &str| name.split('/').any(|part| part.starts_with('.'));
    let dirs = config::find_subdirs(dir).into_iter().filter(|name| !hidden(name)).map(|name| dir.join(name));
    dirs.filter(|dir| config::is_project(dir)).take(MAX_REPOS).max_by_key(|dir| last_change(dir))
}

impl Reader {
    fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), looked: false, base: "HEAD", list: List::default(), counts: HashMap::new() }
    }

    fn answer(&mut self, ask: Ask) -> Answer {
        let start = Instant::now();
        let list = ask.list.then(|| self.find_list().map(|list| self.list = list).map(|()| self.list.clone()));
        let files = if matches!(list, Some(Err(_))) { &[][..] } else { &self.list.files };
        // o arquivo pedido, ou o primeiro se ele não mudou mais
        let doc = match files.iter().find(|f| Some(&f.name) == ask.file.as_ref()).or(files.first()) {
            Some(file) => self.read_file(file, ask.have),
            None => Some(Doc::default()).filter(|d| d.stamp != ask.have),
        };
        Answer { id: ask.id, dir: self.dir.clone(), list, doc, took: start.elapsed() }
    }

    /// A lista da pasta ou, se ela não é um repositório, a do repositório de dentro que mudou por último.
    fn find_list(&mut self) -> Result<List, String> {
        let list = self.read_list();
        if !std::mem::replace(&mut self.looked, true) && list.as_ref().is_err_and(|why| why == NO_REPO) {
            if let Some(dir) = busiest(&self.dir) {
                self.dir = dir;
                return self.read_list();
            }
        }
        list
    }

    fn read_list(&mut self) -> Result<List, String> {
        let run = |args: &[&str]| git(&self.dir, args).map_err(|e| format!("não consegui rodar o git: {e}"));
        let diff = |base| run(&[&DIFF[..], &["--numstat", "-z", base, "--"]].concat());
        self.base = "HEAD";
        let (mut out, ok, _) = diff(self.base)?;
        if !ok {
            let (_, inside, why) = run(&["rev-parse", "--is-inside-work-tree"])?;
            if !inside {
                let none = why.contains("not a git repository") || why.is_empty();
                return Err(if none { NO_REPO.into() } else { why });
            }
            self.base = EMPTY_TREE; // repositório sem nenhum commit
            let (all, ok, _) = diff(self.base)?;
            if !ok {
                return Err("não consegui rodar o git: o repositório não abre".into());
            }
            out = all;
        }
        let mut list = List { files: parse_list(&out), cut: false };
        let (out, _, _) = run(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let mut counts = HashMap::new();
        for (i, name) in out.split(|b| *b == 0).filter(|n| !n.is_empty()).enumerate() {
            if i == MAX_NEW_FILES {
                list.cut = true;
                break;
            }
            let name = String::from_utf8_lossy(name).into_owned();
            let count = self.count(&name);
            list.files.push(FileInfo { name: name.clone(), old: None, new: true, lines: count.2.map(|n| (n, 0)) });
            counts.insert(name, count);
        }
        self.counts = counts;
        Ok(list)
    }

    fn count(&self, name: &str) -> (Option<SystemTime>, u64, Option<usize>) {
        let path = self.dir.join(name);
        let Some(meta) = fs::symlink_metadata(&path).ok().filter(|m| m.is_file() && m.len() <= MAX_COUNT) else {
            return (None, 0, None);
        };
        let (when, size) = (meta.modified().ok(), meta.len());
        if let Some(known) = self.counts.get(name).filter(|c| c.0 == when && c.1 == size && when.is_some()) {
            return *known;
        }
        let data = fs::read(&path).ok().filter(|d| !is_binary(d));
        (when, size, data.map(|d| d.split_inclusive(|b| *b == b'\n').count()))
    }

    /// None se o conteúdo é o do resumo `have`.
    fn read_file(&self, file: &FileInfo, have: u64) -> Option<Doc> {
        let path = self.dir.join(&file.name);
        let data = if file.new {
            from_disk(&path)
        } else {
            let names = [file.old.as_deref().unwrap_or(&file.name), &file.name];
            match git(&self.dir, &[&DIFF[..], &[WHOLE_FILE, self.base, "--"], &names].concat()) {
                Ok((out, true, _)) => Ok(out),
                _ => Err("o git não conseguiu ler este arquivo"),
            }
        };
        let mut hasher = DefaultHasher::new();
        (&file.name, file.new, &data).hash(&mut hasher);
        let stamp = hasher.finish().max(1); // 0 é o painel vazio
        if stamp == have {
            return None;
        }
        let whole = |data: Result<_, _>, kind| data.map_or_else(Doc::note, |data| Doc::whole(to_text(data), kind));
        let mut doc = match data {
            Ok(data) if !file.new => parse(to_text(data)),
            data => whole(data, Kind::Added),
        };
        if doc.rows.is_empty() && doc.note.is_none() && !file.new {
            doc = whole(from_disk(&path), Kind::Same); // só mudou de nome ou de permissão
        }
        if doc.rows.is_empty() && doc.note.is_none() {
            doc.note = Some("arquivo vazio");
        }
        (doc.name, doc.stamp) = (file.name.clone(), stamp);
        doc.study();
        Some(doc)
    }
}

// ---- desenho de uma linha ----

/// Cada letra na tela: a posição dela no texto, o que aparece e quantas colunas ocupa. Tab vira 4
/// espaços. Caractere de controle ou invisível vira `·`, para o conteúdo de um arquivo nunca mandar
/// comandos ao terminal nem esconder algo de você.
fn glyphs(text: &str) -> impl Iterator<Item = (usize, char, u16)> {
    text.char_indices().flat_map(|(i, c)| {
        let (c, width, times) = match c {
            ' '..='~' => (c, 1, 1),
            '\t' => (' ', 1, 4),
            '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}' => ('·', 1, 1),
            '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' => (c, 0, 0), // junta emojis: cada um fica na sua coluna
            c if c.is_control() => ('·', 1, 1),
            c => (c, c.width().unwrap_or(0) as u16, 1),
        };
        std::iter::repeat_n((i, c, width), times)
    })
}

/// Quantas linhas da tela o texto ocupa em `width` colunas.
fn height(text: &str, width: u16) -> u16 {
    let tabs = |text: &str| text.bytes().filter(|b| *b == b'\t').count();
    if text.len() <= width as usize && text.len() + 3 * tabs(text) <= width as usize {
        return 1; // nenhuma letra ocupa mais colunas do que bytes
    }
    let (mut rows, mut x) = (1, 0);
    for (_, _, w) in glyphs(text) {
        if x + w > width.max(2) {
            if rows == MAX_WRAP {
                break;
            }
            (rows, x) = (rows + 1, 0);
        }
        x += w;
    }
    rows
}

/// Caminho em até `max` colunas, cortando o começo.
fn short(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max { path.to_string() } else { format!("…{}", path.chars().skip(n + 1 - max.max(1)).collect::<String>()) }
}

fn count(t: &Theme, lines: (usize, usize)) -> Line<'static> {
    let (added, removed) = lines;
    let mut out = Vec::new();
    if added > 0 || removed == 0 {
        out.push(t.span(t.added, format!("+{added}")));
    }
    if removed > 0 {
        out.push(Span::raw(if out.is_empty() { "" } else { " " }));
        out.push(t.span(t.removed, format!("-{removed}")));
    }
    Line::from(out)
}

/// O alocador guarda para si o que já foi liberado. Um diff ou um terminal ocupam megabytes, então vale devolver.
pub fn give_back() {
    // SAFETY: a chamada só mexe em memória já liberada.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Como o diff aparece. Vem das opções.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    side: bool,
    exact: bool,
    colors: bool,
}

impl Look {
    pub fn new(cfg: &Config) -> Self {
        Self { side: cfg.diff_side_by_side, exact: cfg.diff_exact, colors: cfg.diff_colors }
    }
}

/// As cores de um quadro, já calculadas.
struct Ink<'a> {
    t: &'a Theme,
    look: Look,
    code: [Color; TOKENS],
    /// As mesmas, mais fortes, em cima do trecho exato.
    strong: [Color; TOKENS],
    hatch: Color,
}

impl<'a> Ink<'a> {
    fn new(t: &'a Theme, look: Look) -> Self {
        // na ordem de `Token`
        let code =
            [t.fg, t.keyword, t.control, t.function, t.string, t.number, t.comment, t.kind, t.variable, t.muted];
        Self { t, look, code, strong: code.map(|c| mix(c, t.fg, 0.45)), hatch: mix(t.paper, t.line, 0.35) }
    }
}

/// Um pedaço do texto do arquivo: onde começa e onde termina.
type Piece = (u32, u32);

/// O código selecionado: o pedaço onde começou e o pedaço onde o mouse está.
struct Pick {
    from: Piece,
    to: Piece,
    clicks: u8,
    /// No lado a lado, em que lado: a seleção não passa para o outro.
    old: bool,
    /// Um clique sozinho não seleciona a letra de baixo dele.
    empty: bool,
}

impl Pick {
    fn range(&self) -> Option<Piece> {
        (!self.empty).then(|| (self.from.0.min(self.to.0), self.from.1.max(self.to.1)))
    }
}

/// O arquivo no modo escolhido: em sequência, ou com o antigo ao lado do novo.
#[derive(Default)]
struct Page {
    doc: Doc,
    side: bool,
    /// Só no lado a lado: a linha antiga e a nova em cada altura.
    view: Vec<(u32, u32)>,
}

impl Page {
    fn new(doc: Doc, side: bool) -> Self {
        // arquivo todo novo não tem o lado antigo
        let side = side && !doc.uniform;
        let view = if side { doc.side_by_side() } else { Vec::new() };
        Self { doc, side, view }
    }

    fn len(&self) -> usize {
        if self.side { self.view.len() } else { self.doc.rows.len() }
    }

    /// As linhas do arquivo na altura `i`.
    fn pair(&self, i: usize) -> (u32, u32) {
        if self.side { self.view[i] } else { (i as u32, i as u32) }
    }

    /// A linha do arquivo na altura `i`, e o contrário.
    fn row_at(&self, i: usize) -> usize {
        match self.view.get(i) {
            Some(&(old, NONE)) => old as usize,
            Some(&(_, new)) => new as usize,
            None => i,
        }
    }

    fn line_of(&self, row: usize) -> usize {
        let is = |p: &(u32, u32)| p.0 as usize == row || p.1 as usize == row;
        if self.side { self.view.iter().position(is).unwrap_or(0) } else { row }
    }

    fn kind(&self, i: usize) -> Kind {
        self.doc.rows[self.row_at(i)].kind
    }

    /// Colunas do número da linha, com um espaço depois.
    fn gutter(&self) -> u16 {
        let last = self.doc.rows.last().map_or(0, |r| r.old.max(r.new));
        (last.max(1).ilog10() as u16 + 1).max(4) + 1
    }

    /// A parte antiga e a nova da área. Em sequência, são a mesma.
    fn parts(&self, area: Rect) -> (Rect, Rect) {
        if !self.side {
            return (area, area);
        }
        let w = area.width.saturating_sub(1) / 2;
        let x = area.x + w + 1;
        (Rect { width: w, ..area }, Rect { x, width: area.right().saturating_sub(x), ..area })
    }

    /// Linhas da tela que a altura `i` ocupa: a maior das duas partes.
    fn height(&self, i: usize, (left, right): (Rect, Rect), gutter: u16) -> u16 {
        let height = |row: u32, w: u16| match row {
            NONE => 1,
            row => height(self.doc.text(&self.doc.rows[row as usize]), w.saturating_sub(gutter)),
        };
        match (self.side, self.pair(i)) {
            (true, (old, new)) => height(old, left.width).max(height(new, right.width)),
            (false, (row, _)) => height(row, left.width.saturating_sub(1)), // a coluna do sinal
        }
    }

    /// Até onde dá para descer: o fim do arquivo encosta no fim da tela.
    fn last_top(&self, area: Rect) -> usize {
        let (parts, gutter) = (self.parts(area), self.gutter());
        let (mut top, mut room) = (self.len(), area.height);
        while top > 0 {
            let h = self.height(top - 1, parts, gutter);
            if h > room {
                break;
            }
            room -= h;
            top -= 1;
        }
        top
    }

    /// Onde fica o código de uma linha: depois do número e, em sequência, do sinal.
    fn code(&self, area: Rect, gutter: u16) -> Rect {
        let x = area.x + gutter + !self.side as u16;
        Rect { x, width: area.right().saturating_sub(x), ..area }
    }

    /// O pedaço do texto que está em (x, y): a letra, a palavra (2 cliques) ou a linha (3).
    fn piece(&self, top: usize, area: Rect, (x, y): (u16, u16), old: bool, clicks: u8) -> Option<Piece> {
        let (parts, gutter) = (self.parts(area), self.gutter());
        let row_of = |i: usize| match (self.pair(i), self.side && !old) {
            ((_, new), true) => new,
            ((row, _), false) => row,
        };
        let (mut i, mut line) = (top, y.saturating_sub(area.y));
        while i < self.len() {
            let h = self.height(i, parts, gutter);
            if line < h {
                break;
            }
            (i, line) = (i + 1, line - h);
        }
        let Some(row) = (i < self.len()).then(|| row_of(i)).filter(|row| *row != NONE) else {
            // embaixo do fim, ou onde este lado não tem linha: vale o fim da linha de antes
            let row = (0..i).rev().map(row_of).find(|row| *row != NONE)?;
            let end = self.doc.rows[row as usize].end;
            return Some((end, end));
        };
        let row = &self.doc.rows[row as usize];
        if clicks == 3 {
            return Some((row.start, row.end));
        }
        let text = self.doc.text(row);
        let code = self.code(if self.side && !old { parts.1 } else { parts.0 }, gutter);
        let x = x.clamp(code.x, code.right().max(code.x)) - code.x;
        // o mesmo caminho do `draw_code`
        let (mut at, mut col, mut now) = (text.len(), 0, 0);
        for (i, _, w) in glyphs(text) {
            if col + w > code.width.max(2) {
                (col, now) = (0, now + 1);
            }
            if now > line || now == line && x < col + w {
                at = i;
                break;
            }
            col += w;
        }
        let (mut start, mut end) = (at, at + text[at..].chars().next().filter(|_| now == line).map_or(0, char::len_utf8));
        if clicks == 2 && text[start..end].chars().any(in_word) {
            start = text[..start].rfind(|c| !in_word(c)).map_or(0, |i| i + text[i..].chars().next().map_or(0, char::len_utf8));
            end = text[end..].find(|c| !in_word(c)).map_or(text.len(), |i| end + i);
        }
        Some((row.start + start as u32, row.start + end as u32))
    }

    /// Só o código, sem os números nem os sinais.
    fn picked(&self, pick: &Pick) -> Option<String> {
        let (start, end) = pick.range()?;
        let other = if pick.old { Kind::Added } else { Kind::Removed };
        let rows = self.doc.rows.iter().filter(|r| r.end >= start && r.start <= end);
        let lines = rows.filter(|r| !self.side || r.kind != other);
        let lines: Vec<&str> = lines.map(|r| &self.doc.text[r.start.max(start) as usize..r.end.min(end) as usize]).collect();
        Some(lines.join("\n")).filter(|text| !text.trim().is_empty())
    }

    /// Desenha a partir da altura `top`, até acabar a área.
    fn draw(&self, buf: &mut Buffer, ink: &Ink, top: usize, area: Rect, pick: Option<&Pick>) {
        // em sequência só existe um lado, que é desenhado como o antigo
        let lit = |old: bool| pick.filter(|p| !self.side || p.old == old).and_then(Pick::range).unwrap_or((0, 0));
        let (parts, gutter) = (self.parts(area), self.gutter());
        let mut y = area.y;
        for i in top..self.len() {
            if y >= area.bottom() {
                break;
            }
            let h = self.height(i, parts, gutter).min(area.bottom() - y);
            let (old, new) = self.pair(i);
            self.draw_row(buf, ink, old, true, gutter, Rect { y, height: h, ..parts.0 }, lit(true));
            if self.side {
                self.draw_row(buf, ink, new, false, gutter, Rect { y, height: h, ..parts.1 }, lit(false));
            }
            y += h;
        }
        if self.side {
            for y in area.y..area.bottom() {
                buf[(parts.0.right(), y)].set_symbol("│").set_fg(ink.t.line);
            }
        }
    }

    /// Uma linha do arquivo: o número, o sinal se está em sequência e o código. `old` é a parte antiga,
    /// e `lit` o que está selecionado.
    #[allow(clippy::too_many_arguments)]
    fn draw_row(&self, buf: &mut Buffer, ink: &Ink, row: u32, old: bool, gutter: u16, area: Rect, lit: Piece) {
        let t = ink.t;
        if row == NONE {
            for y in area.y..area.bottom() {
                for cell in row_mut(buf, area.x, y, area.width) {
                    cell.set_symbol("╱").set_fg(ink.hatch);
                }
            }
            return;
        }
        let row = &self.doc.rows[row as usize];
        let (sign, color, back, strong) = match row.kind {
            Kind::Same => (" ", t.line, t.bg, t.bg),
            Kind::Added => ("+", t.added, t.added_line, t.added_text),
            Kind::Removed => ("-", t.removed, t.removed_line, t.removed_text),
        };
        if row.kind != Kind::Same {
            for y in area.y..area.bottom() {
                for cell in row_mut(buf, area.x, y, area.width) {
                    cell.bg = back;
                }
            }
        }
        let mut num = if row.kind == Kind::Removed || self.side && old { row.old } else { row.new };
        let mut x = area.x + gutter - 1;
        while num > 0 && x > area.x {
            x -= 1;
            let digit = (b'0' + (num % 10) as u8) as char;
            buf[(x, area.y)].set_char(digit).set_fg(if row.kind == Kind::Same { t.line } else { t.muted });
            num /= 10;
        }
        if !self.side {
            buf[(area.x + gutter, area.y)].set_symbol(sign).set_fg(color);
        }
        self.draw_code(buf, ink, row, strong, self.code(area, gutter), lit);
    }

    /// O texto de uma linha, quebrado na largura da área.
    fn draw_code(&self, buf: &mut Buffer, ink: &Ink, row: &Row, strong: Color, area: Rect, lit: Piece) {
        let doc = &self.doc;
        let colored = ink.look.colors && !doc.runs.is_empty();
        let plain = if row.kind == Kind::Same { ink.t.muted } else { ink.t.fg };
        // a primeira cor e o primeiro trecho desta linha, e daí em diante só andar
        let mut run = if colored { doc.runs.partition_point(|r| r.at() < row.start) } else { doc.runs.len() };
        let mut exact = match ink.look.exact {
            true => &doc.exact[doc.exact.partition_point(|e| e.end <= row.start)..],
            false => &[],
        };
        let mut token = 0;
        let (mut x, mut y) = (0, 0);
        let mut cells = row_mut(buf, area.x, area.y, area.width);
        for (i, c, w) in glyphs(doc.text(row)) {
            let at = row.start + i as u32;
            while run < doc.runs.len() && doc.runs[run].at() <= at {
                token = doc.runs[run].token();
                run += 1;
            }
            while exact.first().is_some_and(|e| e.end <= at) {
                exact = &exact[1..];
            }
            if x + w > area.width.max(2) {
                (x, y) = (0, y + 1);
                if y >= area.height {
                    if let Some(cell) = cells.last_mut().filter(|_| y == MAX_WRAP) {
                        cell.set_symbol("…"); // não coube inteira
                    }
                    return;
                }
                cells = row_mut(buf, area.x, area.y + y, area.width);
            }
            if w == 0 {
                // acento solto: junta com a letra de antes
                let cell = cells.get_mut((x.max(1) - 1) as usize);
                if let Some(cell) = cell.filter(|c| c.symbol().len() < 16) {
                    let joined = format!("{}{c}", cell.symbol());
                    cell.set_symbol(&joined);
                }
                continue;
            }
            let hit = exact.first().is_some_and(|e| e.start <= at);
            let fg = match (colored, hit) {
                (false, _) => plain,
                (true, false) => ink.code[token],
                (true, true) => ink.strong[token],
            };
            if x + w > area.width {
                return; // nem uma letra larga cabe
            }
            let glyph = &mut cells[x as usize..(x + w) as usize];
            glyph[0].fg = fg;
            if c != ' ' {
                glyph[0].set_char(c);
            }
            if hit {
                glyph.iter_mut().for_each(|cell| cell.bg = strong);
            }
            if (lit.0..lit.1).contains(&at) {
                glyph.iter_mut().for_each(|cell| ink.t.mark(cell));
            }
            x += w;
        }
    }
}

/// Duas linhas de exemplo, para as opções mostrarem como vai ficar.
pub fn sample(buf: &mut Buffer, t: &Theme, look: Look, area: Rect) {
    let mut doc = parse("@@ -1 +1 @@\n-return peso * 1.2\n+return peso * faixa\n".into());
    doc.name = "exemplo.ts".into();
    doc.study();
    let page = Page::new(doc, look.side);
    let area = Rect { height: area.height.min(page.len() as u16), ..area };
    page.draw(buf, &Ink::new(t, look), 0, area, None);
}

// ---- o painel ----

/// Onde ficou cada parte no último desenho, para o mouse.
#[derive(Clone, Copy, Default)]
struct Areas {
    /// A pasta de onde o diff vem.
    path: Rect,
    list: Rect,
    code: Rect,
}

pub struct Diff {
    dir: PathBuf,
    ask: Sender<Ask>,
    answer: Receiver<Answer>,
    /// Fica legível quando uma leitura termina.
    ready: UnixStream,
    /// A thread parou por um erro.
    dead: bool,
    /// Último pedido feito e último respondido.
    asked: u64,
    answered: u64,
    /// Quando ler de novo. None enquanto a leitura atual não termina.
    next: Option<Instant>,
    done: Instant,
    took: Duration,

    /// None até a primeira leitura.
    list: Option<Result<List, String>>,
    selected: Option<String>,
    page: Page,
    pick: Option<Pick>,
    /// Primeira linha visível do arquivo e da lista, e até onde o arquivo desce.
    top: usize,
    last: usize,
    list_top: usize,
    /// Onde estão as mudanças, uma posição por linha da barra de rolagem.
    marks: Vec<Option<Kind>>,
    areas: Areas,
}

impl Diff {
    pub fn new(dir: &Path) -> io::Result<Self> {
        let (ask, asked) = channel::<Ask>();
        let (answered, answer) = channel();
        let (ready, mut notify) = UnixStream::pair()?;
        ready.set_nonblocking(true)?;
        let mut reader = Reader::new(dir);
        // termina sozinha quando o painel é descartado: o canal fecha
        std::thread::Builder::new().name(THREAD.into()).spawn(move || {
            while let Ok(mut ask) = asked.recv() {
                // vários cliques seguidos: só o último interessa
                while let Ok(newer) = asked.try_recv() {
                    ask = Ask { list: ask.list || newer.list, ..newer };
                }
                let answer = reader.answer(ask);
                let same = answer.doc.is_none();
                if answered.send(answer).is_err() || notify.write_all(&[0]).is_err() {
                    return;
                }
                if same {
                    give_back(); // o que foi lido só para comparar
                }
            }
        })?;
        let mut diff = Self {
            dir: dir.to_path_buf(),
            ask,
            answer,
            ready,
            dead: false,
            asked: 0,
            answered: 0,
            next: None,
            done: Instant::now(),
            took: Duration::ZERO,
            list: None,
            selected: None,
            page: Page::default(),
            pick: None,
            top: 0,
            last: 0,
            list_top: 0,
            marks: Vec::new(),
            areas: Areas::default(),
        };
        diff.refresh();
        Ok(diff)
    }

    fn send(&mut self, list: bool) {
        self.asked += 1;
        let _ = self.ask.send(Ask { id: self.asked, list, file: self.selected.clone(), have: self.page.doc.stamp });
        self.next = None;
    }

    /// Pede uma leitura nova, se não houver uma em andamento.
    pub fn refresh(&mut self) {
        if self.asked == self.answered {
            self.send(true);
        }
    }

    /// O harness escreveu algo: pode ter mudado um arquivo, então a próxima leitura vem logo.
    /// Num repositório lento, a espera cresce junto, para o git usar no máximo 1/10 do tempo.
    pub fn touched(&mut self) {
        if let Some(next) = &mut self.next {
            *next = (*next).min(self.done + ACTIVE.max(self.took * 10));
        }
    }

    /// O que o loop espera. -1 se a thread parou: o canal fechado acordaria o loop sem parar.
    pub fn fd(&self) -> RawFd {
        if self.dead { -1 } else { self.ready.as_raw_fd() }
    }

    pub fn next(&self) -> Option<Instant> {
        self.next
    }

    /// Recebe a leitura que terminou. Devolve se a tela mudou.
    pub fn receive(&mut self) -> bool {
        let end = loop {
            match self.ready.read(&mut [0; 16]) {
                Ok(0) => break true,
                Ok(_) => {}
                Err(_) => break false,
            }
        };
        let mut changed = false;
        while let Ok(Answer { id, dir, list, doc, took }) = self.answer.try_recv() {
            (self.answered, self.done) = (id, Instant::now());
            self.dir = dir;
            if list.is_some() {
                self.took = took;
                changed |= self.list != list;
                self.list = list;
            }
            if id == self.asked {
                self.next = Some(self.done + IDLE.max(self.took * 10));
            }
            // resposta de um arquivo que já não é o escolhido: a certa vem em seguida
            let known = self.files().iter().any(|f| Some(&f.name) == self.selected.as_ref());
            if let Some(doc) = doc.filter(|d| !known || self.selected.as_ref() == Some(&d.name)) {
                self.replace(doc);
                changed = true;
                give_back();
            }
        }
        if end {
            (self.dead, self.next) = (true, None);
            self.list = Some(Err("não consegui rodar o git: feche e abra o diff de novo".into()));
        }
        changed || end
    }

    /// Mostra outro arquivo a partir da primeira mudança, ou atualiza o mesmo sem tirar você do lugar.
    fn replace(&mut self, doc: Doc) {
        self.pick = None; // o texto mudou de lugar
        let mut row = self.page.row_at(self.top);
        let side = self.page.side;
        let old = std::mem::replace(&mut self.page, Page::new(doc, side)).doc;
        let doc = &self.page.doc;
        if self.selected.as_ref() == Some(&old.name) && old.name == doc.name {
            let same = |(a, b): (&Row, &Row)| a.kind == b.kind && old.text(a) == doc.text(b);
            let equal = old.rows.iter().zip(&doc.rows).take_while(|p| same(*p)).count();
            if equal < row {
                row = (row + doc.rows.len()).saturating_sub(old.rows.len()); // mudou acima
            }
            self.top = self.page.line_of(row.min(doc.rows.len().saturating_sub(1)));
        } else {
            self.top = self.page.line_of(doc.first_change()).saturating_sub(BEFORE);
            self.selected = Some(doc.name.clone());
            self.show_selected();
        }
        self.fit();
    }

    /// Troca entre em sequência e lado a lado, na mesma linha do arquivo.
    fn turn(&mut self, side: bool) {
        self.pick = None;
        let row = self.page.row_at(self.top);
        let doc = std::mem::take(&mut self.page).doc;
        self.page = Page::new(doc, side);
        self.top = self.page.line_of(row);
        self.fit();
    }

    /// Fecha o painel e devolve a memória dele ao sistema.
    pub fn close(mut self) {
        (self.page, self.list) = (Page::default(), None);
        give_back();
    }

    fn files(&self) -> &[FileInfo] {
        match &self.list {
            Some(Ok(list)) => &list.files,
            _ => &[],
        }
    }

    /// Rola a lista até o arquivo escolhido aparecer.
    fn show_selected(&mut self) {
        let h = self.areas.list.height as usize;
        if let Some(at) = self.files().iter().position(|f| Some(&f.name) == self.selected.as_ref()) {
            self.list_top = self.list_top.min(at).max((at + 1).saturating_sub(h.max(1)));
        }
    }

    /// Refaz o que depende do arquivo, do modo e do tamanho: o fim da rolagem e as marcas dela.
    fn fit(&mut self) {
        let code = self.areas.code;
        self.last = self.page.last_top(code);
        self.top = self.top.min(self.last);
        let (n, h) = (self.page.len(), code.height as usize);
        self.marks.clear();
        self.marks.resize(h, None);
        if h == 0 || self.page.doc.uniform {
            return; // arquivo todo novo: marcar tudo não diz nada
        }
        for i in 0..n {
            let kind = self.page.kind(i);
            let mark = &mut self.marks[i * h / n];
            // no mesmo ponto, a linha nova ganha da removida
            if kind != Kind::Same && *mark != Some(Kind::Added) {
                *mark = Some(kind);
            }
        }
    }

    /// A pasta de onde o diff vem.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // ---- mouse ----

    /// (x, y) está em cima do caminho?
    pub fn on_path(&self, x: u16, y: u16) -> bool {
        self.areas.path.contains((x, y).into())
    }

    /// Roda: rola a parte que está embaixo do ponteiro.
    pub fn wheel(&mut self, x: u16, y: u16, down: bool) {
        let step = if down { STEP } else { -STEP };
        if self.areas.list.contains((x, y).into()) {
            let max = self.files().len().saturating_sub(self.areas.list.height as usize);
            self.list_top = self.list_top.saturating_add_signed(step.signum()).min(max);
        } else {
            self.top = self.top.saturating_add_signed(step).min(self.last);
        }
    }

    /// Uma tecla de rolar o código. Devolve se era uma delas.
    pub fn key(&mut self, key: &[u8]) -> bool {
        let page = self.areas.code.height.saturating_sub(1).max(1) as isize;
        self.top = match key {
            b"\x1b[A" | b"\x1bOA" => self.top.saturating_sub(1),
            b"\x1b[B" | b"\x1bOB" => self.top + 1,
            b"\x1b[5~" => self.top.saturating_add_signed(-page),
            b"\x1b[6~" => self.top.saturating_add_signed(page),
            b"\x1b[H" | b"\x1bOH" | b"\x1b[1~" => 0,
            b"\x1b[F" | b"\x1bOF" | b"\x1b[4~" => self.last,
            _ => return false,
        }
        .min(self.last);
        true
    }

    /// Clique: num arquivo da lista, abre ele. Devolve se foi na barra de rolagem.
    pub fn click(&mut self, x: u16, y: u16) -> bool {
        let Areas { list, code, .. } = self.areas;
        if list.contains((x, y).into()) {
            let name = self.files().get(self.list_top + (y - list.y) as usize).map(|f| f.name.clone());
            if name.is_some() && name != self.selected {
                self.selected = name;
                self.send(false);
            }
            return false;
        }
        let bar = x == code.right() && (code.y..code.bottom()).contains(&y);
        if bar {
            self.drag(y);
        }
        bar
    }

    /// Começa a selecionar em (x, y), por letra, palavra ou linha. Devolve se há código ali.
    pub fn select(&mut self, x: u16, y: u16, clicks: u8) -> bool {
        let code = self.areas.code;
        if !code.contains((x, y).into()) || self.page.doc.note.is_some() {
            return false;
        }
        let old = self.page.side && x <= self.page.parts(code).0.right();
        let from = self.page.piece(self.top, code, (x, y), old, clicks);
        self.pick = from.map(|from| Pick { from, to: from, clicks, old, empty: clicks == 1 });
        self.pick.is_some()
    }

    /// Leva a seleção até (x, y). Em cima ou embaixo do código, rola.
    pub fn extend(&mut self, x: u16, y: u16) {
        let code = self.areas.code;
        let Some(pick) = &mut self.pick else { return };
        if y < code.y {
            self.top = self.top.saturating_sub(1);
        } else if y >= code.bottom() {
            self.top = (self.top + 1).min(self.last);
        }
        let y = y.clamp(code.y, code.bottom().saturating_sub(1).max(code.y));
        if let Some(to) = self.page.piece(self.top, code, (x, y), pick.old, pick.clicks) {
            pick.to = to;
            pick.empty &= to == pick.from;
        }
    }

    /// O código selecionado.
    pub fn selected(&self) -> Option<String> {
        self.page.picked(self.pick.as_ref()?)
    }

    /// Arrasta a barra de rolagem até a linha `y`.
    pub fn drag(&mut self, y: u16) {
        let code = self.areas.code;
        let at = y.clamp(code.y, code.bottom().saturating_sub(1).max(code.y)) - code.y;
        self.top = self.last * at as usize / (code.height as usize).saturating_sub(1).max(1);
    }

    // ---- desenho ----

    /// `hover`: o mouse está em cima do caminho.
    pub fn draw(&mut self, buf: &mut Buffer, t: &Theme, look: Look, area: Rect, hover: bool) {
        for y in area.y..area.bottom() {
            for cell in row_mut(buf, area.x, y, area.width) {
                cell.reset();
                (cell.fg, cell.bg) = (t.fg, t.bg);
            }
        }
        // margem de uma coluna dos dois lados
        let (x, w) = (area.x + 1, area.width.saturating_sub(2) as usize);
        self.areas.path = Rect::default();
        if w < 8 || area.height < 6 {
            return;
        }
        if self.list.is_some() {
            // antes da primeira leitura ele ainda pode mudar
            let path = Line::from(vec![
                t.span(if hover { t.accent } else { t.muted }, short(&config::display(&self.dir), w - 2)),
                t.span(if hover { t.accent } else { t.line }, " ▾"),
            ]);
            self.areas.path = Rect { x, y: area.y, width: path.width() as u16, height: 1 };
            put(buf, x, area.y, path);
        }
        let message = |buf: &mut Buffer, y: u16, text: &str| {
            let chars: Vec<char> = text.chars().collect();
            for (y, line) in (y..area.bottom()).zip(chars.chunks(w)) {
                put(buf, x, y, t.span(t.muted, line.iter().collect::<String>()));
            }
        };
        let n = match &self.list {
            None => return,
            Some(Err(why)) => return message(buf, area.y + 1, why),
            Some(Ok(list)) if list.files.is_empty() => {
                return message(buf, area.y + 1, "nada mudou desde o último commit");
            }
            Some(Ok(list)) => list.files.len(),
        };

        // lista de arquivos: até 1/4 da altura, o resto rola
        let rows = (n as u16).min((area.height / 4).max(3)).min(area.height - 5);
        let list = Rect { x: area.x, y: area.y + 3, width: area.width, height: rows };
        let code_y = list.bottom() + 1;
        // a última coluna é a da rolagem
        let code = Rect::new(area.x, code_y, area.width - 1, area.bottom().saturating_sub(code_y));
        let before = self.areas;
        (self.areas.list, self.areas.code) = (list, code);
        let side = look.side && area.width >= SIDE && !self.page.doc.uniform;
        if side != self.page.side {
            self.turn(side);
        } else if before.code != code {
            self.fit();
        }
        if before.list.height != list.height {
            self.show_selected();
        }
        self.draw_list(buf, t, area);

        // o nome fica preso em cima do arquivo
        put(buf, area.x, list.bottom(), t.span(t.line, "─".repeat(area.width as usize)));
        if let Some(name) = &self.selected {
            // o caminho inteiro já está na lista
            let name = name.rsplit('/').next().unwrap_or(name);
            put(buf, x, list.bottom(), t.bold(format!(" {} ", crate::theme::truncate(name, w.saturating_sub(4)))));
        }
        match self.page.doc.note {
            Some(note) => message(buf, code.y, note),
            None => {
                self.page.draw(buf, &Ink::new(t, look), self.top, code, self.pick.as_ref());
                self.draw_bar(buf, t, code);
            }
        }
    }

    fn draw_list(&self, buf: &mut Buffer, t: &Theme, area: Rect) {
        let Some(Ok(List { files, cut })) = &self.list else { return };
        let list = self.areas.list;
        let (x, w) = (area.x + 1, area.width.saturating_sub(2) as usize);
        let right = |buf: &mut Buffer, y: u16, line: Line<'static>| {
            put(buf, area.right().saturating_sub(1 + line.width() as u16), y, line);
        };
        let n = files.len();
        let more = if *cut { " ou mais" } else { "" };
        put(buf, x, area.y + 1, t.span(t.muted, format!("{n}{more} {}", if n == 1 { "arquivo" } else { "arquivos" })));
        let sum = files.iter().filter_map(|f| f.lines).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        right(buf, area.y + 1, count(t, sum));

        for (y, file) in (list.y..list.bottom()).zip(files.iter().skip(self.list_top)) {
            let on = Some(&file.name) == self.selected.as_ref();
            let info = match file.lines {
                Some(lines) => count(t, lines),
                None => Line::from(t.span(t.muted, if file.new { "novo" } else { "binário" })),
            };
            let name = short(&file.name, w.saturating_sub(info.width() + 2));
            put(buf, x, y, if on { t.strong(t.accent, name) } else { t.span(t.fg, name) });
            right(buf, y, info);
            if on {
                buf.set_style(Rect { y, height: 1, ..list }, Style::new().bg(t.select));
            }
        }
    }

    /// A barra de rolagem, só quando há o que rolar. As cores mostram onde estão as mudanças.
    fn draw_bar(&self, buf: &mut Buffer, t: &Theme, code: Rect) {
        let (last, h) = (self.last, code.height as usize);
        if last == 0 || h == 0 {
            return;
        }
        let size = (h * h / (last + h)).clamp(1, h);
        let at = (h - size) * self.top.min(last) / last;
        for (i, mark) in self.marks.iter().enumerate().take(h) {
            let cell = &mut buf[(code.right(), code.y + i as u16)];
            cell.set_bg(if (at..at + size).contains(&i) { t.line } else { t.bg });
            if let Some(kind) = mark {
                cell.set_symbol("▐").set_fg(if *kind == Kind::Added { t.added } else { t.removed });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_a_lista_e_o_arquivo() {
        let files = parse_list(b"2\t1\tsrc/a b.rs\x000\t0\t\0velho.txt\0novo.txt\0-\t-\tx.png\0");
        let seen: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.old.as_deref(), f.lines)).collect();
        assert_eq!(
            seen,
            [("src/a b.rs", None, Some((2, 1))), ("novo.txt", Some("velho.txt"), Some((0, 0))), ("x.png", None, None)]
        );

        let doc = parse(
            "diff --git a/a b/a\nindex 1..2 100644\n--- a/a\n+++ b/a\n@@ -1,3 +1,4 @@ fn x\n um\n--- tres\n+dois\n\
             +++ quatro\n fim\n\\ No newline at end of file\n"
                .into(),
        );
        let rows: Vec<_> = doc.rows.iter().map(|r| (r.kind, r.old, r.new, doc.text(r))).collect();
        // `--- tres` e `+++ quatro` são código, não cabeçalho
        assert_eq!(
            rows,
            [
                (Kind::Same, 1, 1, "um"),
                (Kind::Removed, 2, 2, "-- tres"),
                (Kind::Added, 3, 2, "dois"),
                (Kind::Added, 3, 3, "++ quatro"),
                (Kind::Same, 3, 4, "fim"),
            ]
        );
        assert_eq!(hunk("@@ -1 +0,0 @@"), Some((1, 1, 0, 0)));
    }

    #[test]
    fn quebra_e_limpa_a_linha() {
        let look = Look { side: false, exact: true, colors: true };
        // o que aparece de uma linha em `w` colunas, sem o número e o sinal
        let show = |text: &str, w: u16| {
            let mut doc = Doc::whole(text.into(), Kind::Same);
            doc.study();
            let area = Rect::new(0, 0, w + 6, 14);
            let mut buf = Buffer::empty(area);
            let t = crate::theme::for_config(&Config::default()).0;
            Page::new(doc, false).draw(&mut buf, &Ink::new(&t, look), 0, area, None);
            let line = |y| (6..w + 6).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string();
            let lines: Vec<String> = (0..height(text, w)).map(line).collect();
            assert!((height(text, w)..14).all(|y| line(y).is_empty()));
            lines
        };
        assert_eq!(show("\tab", 4), ["", "ab"]);
        assert_eq!(show("a\x1b[2Jb\u{202e}c", 20), ["a·[2Jb·c"]);
        assert_eq!(show("日本語", 4), ["日 本", "語"]); // a célula vazia é a outra metade da letra
        assert_eq!(show("e\u{301}!", 4), ["e\u{301}!"]);
        let long = show(&"x".repeat(1000), 10);
        assert!(long.len() == MAX_WRAP as usize && long[11].ends_with('…'));
        assert_eq!(short("src/pasta/a.rs", 6), "…/a.rs");
    }

    #[test]
    fn lado_a_lado() {
        let mut doc = parse("@@ -1,5 +1,6 @@\n um\n-fn a(x) {\n-  velho\n+fn a(x, y) {\n+  let z = 1;\n+  outra coisa\n fim\n-so antiga\n".into());
        doc.name = "a.rs".into();
        doc.study();
        let page = Page::new(doc, true);
        assert_eq!(page.view, [(0, 0), (1, 3), (2, 4), (NONE, 5), (6, 6), (7, NONE)]);
        assert_eq!(page.view.iter().enumerate().map(|(i, _)| page.line_of(page.row_at(i))).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
        assert_eq!(page.kind(1), Kind::Added);
        assert_eq!(page.kind(5), Kind::Removed);

        let t = crate::theme::for_config(&Config::default()).0;
        let look = Look { side: true, exact: true, colors: true };
        let area = Rect::new(0, 0, 41, 7);
        let mut buf = Buffer::empty(area);
        page.draw(&mut buf, &Ink::new(&t, look), 0, area, None);
        let line = |y| (0..41).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string();
        assert_eq!(line(1), "   2 fn a(x) {      │   2 fn a(x, y) {");
        assert_eq!(line(3), format!("{}│   4   outra coisa", "╱".repeat(20)));
        assert_eq!(line(4), "   4 fim            │   5 fim");
        assert_eq!(line(5), format!("   5 so antiga      │{}", "╱".repeat(20)));
        // a palavra da linguagem e o trecho exato, só do lado novo
        assert_eq!((buf[(5, 1)].fg, buf[(5, 1)].bg), (t.keyword, t.removed_line));
        assert_eq!((buf[(26, 1)].bg, buf[(32, 1)].bg, buf[(35, 1)].bg), (t.added_line, t.added_text, t.added_line));

        // arquivo todo novo não tem lado antigo
        let mut doc = Doc::whole("a\nb".into(), Kind::Added);
        doc.study();
        assert!(!Page::new(doc, true).side);
    }

    #[test]
    fn seleciona_o_codigo() {
        let read = |side| {
            let mut doc = parse("@@ -1,4 +1,4 @@\n um dois\n-fn velha(x)\n+fn nova(é, y)\n+\tlinha comprida demais\n fim\n-so antiga\n".into());
            doc.study();
            Page::new(doc, side)
        };
        let area = Rect::new(10, 5, 22, 10); // em sequência o código começa na coluna 16 e tem 16
        let pick = |page: &Page, a: (u16, u16), b: (u16, u16), old: bool, clicks: u8| {
            let (from, to) = (page.piece(0, area, a, old, clicks).unwrap(), page.piece(0, area, b, old, clicks).unwrap());
            page.picked(&Pick { from, to, clicks, old, empty: false })
        };
        let page = read(false);
        assert_eq!(pick(&page, (16, 5), (17, 5), false, 1).as_deref(), Some("um"));
        assert_eq!(pick(&page, (19, 5), (18, 7), false, 1).as_deref(), Some("dois\nfn velha(x)\nfn ")); // sem número nem sinal
        assert_eq!(pick(&page, (18, 7), (19, 5), false, 1).as_deref(), Some("dois\nfn velha(x)\nfn "));
        assert_eq!(pick(&page, (24, 7), (24, 7), false, 1).as_deref(), Some("é"));
        assert_eq!(pick(&page, (20, 7), (20, 7), false, 2).as_deref(), Some("nova"));
        assert_eq!(pick(&page, (12, 7), (12, 7), false, 3).as_deref(), Some("fn nova(é, y)")); // em cima do número
        // a linha comprida quebra em duas, e volta inteira: `\tlinha compri` + `da demais`
        assert_eq!(pick(&page, (16, 9), (17, 9), false, 1).as_deref(), Some("da"));
        assert_eq!(pick(&page, (16, 8), (31, 9), false, 1).as_deref(), Some("\tlinha comprida demais"));
        assert_eq!(pick(&page, (16, 10), (30, 14), false, 1).as_deref(), Some("fim\nso antiga")); // embaixo do fim

        // lado a lado: só o lado onde começou
        let page = read(true);
        let area = Rect::new(0, 0, 61, 10);
        let pick = |a, b, old| {
            let (from, to) = (page.piece(0, area, a, old, 1).unwrap(), page.piece(0, area, b, old, 1).unwrap());
            page.picked(&Pick { from, to, clicks: 1, old, empty: false }).unwrap()
        };
        assert_eq!(pick((5, 0), (20, 3), true), "um dois\nfn velha(x)\nfim");
        assert_eq!(pick((36, 1), (60, 4), false), "fn nova(é, y)\n\tlinha comprida demais\nfim");

        // qualquer ponto de qualquer tamanho cai numa letra inteira
        for (side, w) in [false, true].into_iter().flat_map(|side| (0..40).map(move |w| (side, w))) {
            let page = read(side);
            for (x, y) in (0..45).flat_map(|x| (0..12).map(move |y| (x, y))) {
                for (old, clicks) in [(false, 1), (true, 2)] {
                    let at = page.piece(0, Rect::new(2, 1, w, 9), (x, y), old, clicks);
                    assert!(at.is_none_or(|(a, b)| page.doc.text.get(a as usize..b as usize).is_some()));
                }
            }
        }
    }

    fn sh(dir: &Path, script: &str) {
        let ok = Command::new("sh").arg("-c").arg(script).current_dir(dir).stdout(Stdio::null()).status().unwrap();
        assert!(ok.success());
    }

    /// Espera a resposta do último pedido.
    fn wait(d: &mut Diff) {
        while d.asked != d.answered {
            d.receive();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Cada arquivo gera um aviso do git. Juntos, eles passam do que cabe no canal de erros.
    #[test]
    fn avisos_do_git_nao_travam_a_leitura() {
        let dir = std::env::temp_dir().join(format!("devtator-avisos-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        sh(&dir, "git init -q . && for i in $(seq 900); do echo a > nome-comprido-para-o-aviso-ocupar-mais-espaco-$i; done
            git add . && git -c user.name=t -c user.email=t@t commit -qm x && git config core.autocrlf true
            for i in $(seq 900); do echo b >> nome-comprido-para-o-aviso-ocupar-mais-espaco-$i; done");
        let (done, wait) = channel();
        let at = dir.clone();
        std::thread::spawn(move || done.send(Reader::new(&at).read_list().map(|l| l.files.len())));
        assert_eq!(wait.recv_timeout(Duration::from_secs(20)).expect("o git travou"), Ok(900));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Se a thread parar, o painel avisa e o loop deixa de esperar por ela.
    #[test]
    fn thread_parada_nao_acorda_o_loop() {
        let mut d = Diff::new(Path::new("/proc/self/fdinfo")).unwrap(); // sem nada dentro para procurar
        wait(&mut d);
        assert!(d.fd() >= 0);
        d.ready = UnixStream::pair().unwrap().0; // o outro lado já fechou
        assert!(d.receive());
        assert_eq!((d.fd(), d.next()), (-1, None));
        assert!(matches!(&d.list, Some(Err(why)) if why.contains("abra o diff de novo")));
    }

    /// Pasta sem git: abre o repositório de dentro com a mudança mais recente, e fica nele.
    #[test]
    fn procura_o_repositorio_dentro_da_pasta() {
        let dir = std::env::temp_dir().join(format!("devtator-dentro-{}", std::process::id()));
        fs::create_dir_all(dir.join("vazia")).unwrap();
        let find = |at: &str| {
            let mut d = Diff::new(&dir.join(at)).unwrap();
            wait(&mut d);
            (d.dir().strip_prefix(&dir).unwrap().display().to_string(), d.list.clone().unwrap().map(|l| l.files.len()))
        };
        assert_eq!(find("vazia"), ("vazia".into(), Err(NO_REPO.into())));
        sh(&dir, "for i in parado velho grupo/novo; do mkdir -p $i && cd $i && git init -q . && echo a > a && git add . &&
            git -c user.name=t -c user.email=t@t commit -qm x && cd - > /dev/null; done
            echo b > velho/a && touch -d '2 days ago' velho/a && echo b > grupo/novo/b && touch -d '1 day ago' grupo/novo/b");
        assert_eq!(find(""), ("grupo/novo".into(), Ok(1))); // nem o parado, que tem o commit mais novo
        sh(&dir, "touch velho/a");
        assert_eq!(find(""), ("velho".into(), Ok(1)));
        assert_eq!(find("parado"), ("parado".into(), Ok(0))); // é um repositório: não procura outro
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mostra_um_arquivo_inteiro_de_cada_vez() {
        let dir = std::env::temp_dir().join(format!("devtator-diff-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(Reader::new(&dir).read_list().is_err_and(|e| e.contains("não é um repositório")));
        sh(&dir, "git init -q && seq 200 > a.txt && seq 9 > velho && git add .");
        // sem commit ainda
        assert_eq!(Reader::new(&dir).read_list().unwrap().files[0].lines, Some((200, 0)));
        sh(&dir, "git -c user.name=t -c user.email=t@t commit -qm x && sed -i '100s/.*/cem/' a.txt && git mv velho nome");
        sh(&dir, "seq 500 > novo.txt && ln -s /dev/zero link && printf 'a\\0b' > bin && : > vazio");

        let mut d = Diff::new(&dir).unwrap();
        wait(&mut d);
        let names: Vec<_> = d.files().iter().map(|f| (f.name.as_str(), f.lines)).collect();
        let list = [("a.txt", Some((1, 1))), ("nome", Some((0, 0))), ("bin", None), ("link", None)];
        assert_eq!(names, [&list[..], &[("novo.txt", Some((500, 0))), ("vazio", Some((0, 0)))]].concat());

        let t = crate::theme::for_config(&Config::default()).0;
        let look = Look::new(&Config::default());
        let area = Rect::new(10, 1, 50, 30);
        let mut buf = Buffer::empty(Rect::new(0, 0, 60, 31));
        d.draw(&mut buf, &t, look, area, false);
        // o arquivo inteiro, aberto um pouco antes da mudança
        assert_eq!((d.page.doc.name.as_str(), d.page.doc.rows.len(), d.top), ("a.txt", 201, 96));
        assert_eq!(d.marks.iter().flatten().count(), 1);
        for _ in 0..100 {
            d.wheel(30, 25, true); // a rolagem para no fim dele
        }
        assert_eq!((d.page.doc.name.as_str(), d.top), ("a.txt", 201 - d.areas.code.height as usize));
        for _ in 0..100 {
            d.wheel(30, 25, false);
        }
        assert_eq!(d.top, 0);

        // uma linha nova acima do que você lê não tira você do lugar
        d.top = 150;
        sh(&dir, "sed -i '1i zero' a.txt");
        d.refresh();
        wait(&mut d);
        assert_eq!((d.page.doc.rows.len(), d.top), (202, 151));

        let mut open = |name: &str| {
            let at = d.files().iter().position(|f| f.name == name).unwrap();
            d.list_top = at;
            d.click(12, d.areas.list.y);
            wait(&mut d);
            d.draw(&mut buf, &t, look, area, false);
            (d.page.doc.name.clone(), d.page.doc.rows.len(), d.page.doc.note)
        };
        assert_eq!(open("novo.txt"), ("novo.txt".into(), 500, None));
        assert_eq!(open("nome"), ("nome".into(), 9, None)); // só mudou de nome
        assert_eq!(open("bin").2, Some("arquivo binário"));
        assert_eq!(open("link").2, Some("não é um arquivo de texto"));
        assert_eq!(open("vazio").2, Some("arquivo vazio"));
        open("novo.txt");
        assert!(d.click(59, 30)); // barra de rolagem
        assert_eq!(d.top, d.last);

        // o arquivo aberto sumiu: volta para o primeiro
        fs::remove_file(dir.join("novo.txt")).unwrap();
        d.refresh();
        wait(&mut d);
        assert_eq!(d.selected.as_deref(), Some("a.txt"));
        for (w, h) in [(1, 1), (8, 6), (20, 8), (60, 31)] {
            d.draw(&mut buf, &t, look, Rect::new(0, 0, w, h), false);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Quanto custa cada parte. `cargo test --release mede -- --ignored --nocapture`
    #[test]
    #[ignore = "só mede"]
    fn mede_o_diff() {
        let time = |what: &str, n: u32, f: &mut dyn FnMut()| {
            let start = Instant::now();
            (0..n).for_each(|_| f());
            println!("{what:45} {:9.1} µs", start.elapsed().as_secs_f64() * 1e6 / n as f64);
        };
        let source = include_str!("diff.rs");
        // 5 mil linhas, com uma mudança a cada 7
        let mut text = String::from("@@ -1,5000 +1,5000 @@\n");
        for (i, line) in source.lines().cycle().take(5000).enumerate() {
            match i % 7 {
                3 => text += &format!("-{line}\n+{} // {i}\n", line.replace("self", "this")),
                _ => text += &format!(" {line}\n"),
            }
        }
        println!("{} KB", text.len() / 1024);
        let read = |text: &str| {
            let mut doc = parse(text.into());
            doc.name = "a.rs".into();
            doc
        };
        time("ler as linhas", 20, &mut || drop(read(&text)));
        time("cores", 20, &mut || read(&text).color());
        time("tudo", 20, &mut || read(&text).study());
        let t = crate::theme::for_config(&Config::default()).0;
        for side in [false, true] {
            let look = Look { side, exact: true, colors: true };
            let mut doc = read(&text);
            doc.study();
            let mut d = Diff::new(Path::new("/")).unwrap();
            d.list = Some(Ok(List { files: vec![FileInfo { name: "a.rs".into(), old: None, new: false, lines: None }], cut: false }));
            d.replace(doc);
            let area = Rect::new(90, 1, 90, 44);
            let mut buf = Buffer::empty(Rect::new(0, 0, 180, 45));
            d.draw(&mut buf, &t, look, area, false);
            time(&format!("um quadro do painel, lado a lado: {side}"), 2000, &mut || d.draw(&mut buf, &t, look, area, false));
            time("trocar de modo", 50, &mut || d.turn(side));
        }
    }
}
