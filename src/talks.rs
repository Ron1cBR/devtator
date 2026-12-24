//! As últimas conversas do Claude Code, para continuar de onde você parou.
//!
//! O devtator não grava nada: o Claude já guarda cada conversa em `projects/<pasta>/<número>.jsonl`.
//! Esse formato é interno dele, então o que não for entendido só deixa de aparecer.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use memchr::memmem;

use crate::{config, sys};

/// Quantas conversas aparecem.
const SHOWN: usize = 3;
/// Quantos arquivos abrir, no máximo, até achar as conversas que aparecem.
const MAX_TRIES: usize = 20;
/// Quanto ler do começo e do fim de cada arquivo. O resto pode ter dezenas de MB.
const EDGE: u64 = 64 << 10;
/// Segunda tentativa no fim do arquivo, se a última mensagem for enorme.
const FAR: u64 = 1 << 20;

#[derive(Debug, PartialEq)]
pub struct Talk {
    pub id: String,
    /// O nome que o Claude deu, ou a sua última mensagem.
    pub name: String,
    /// A pasta onde ela começou: só de lá o Claude consegue voltar.
    pub dir: PathBuf,
    when: SystemTime,
}

impl Talk {
    #[cfg(test)]
    pub fn fake(n: usize, name: &str, dir: PathBuf) -> Self {
        Self { id: format!("aaaaaaaa-0000-4000-8000-{n:012}"), name: name.into(), dir, when: SystemTime::now() }
    }

    /// Há quanto tempo foi: `há 5 min`, `ontem` ou `12/11`.
    pub fn ago(&self, now: SystemTime) -> String {
        let secs = |t: SystemTime| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let (then, now) = (secs(self.when), secs(now));
        let ((day, date), (today, _)) = (local_day(then), local_day(now));
        match (now - then, today - day) {
            (..60, _) => "agora".into(),
            (s @ ..3600, _) => format!("há {} min", s / 60),
            (s @ ..86400, _) => format!("há {} h", s / 3600),
            (_, ..2) => "ontem".into(),
            (_, days @ ..7) => format!("há {days} dias"),
            _ => date,
        }
    }
}

/// O dia no horário local, contado desde 1970, e como `dd/mm`.
fn local_day(secs: i64) -> (i64, String) {
    let at = sys::local_time(secs);
    let past = at.year - 1; // os anos completos, cada um com os seus dias
    let days = past * 365 + past / 4 - past / 100 + past / 400 + at.day_of_year;
    (days - 719_162, format!("{:02}/{:02}", at.day, at.month))
}

// ---- o comando ----

/// O comando só abre o Claude, e aceita mais um argumento no fim?
pub fn is_claude(cmd: &str) -> bool {
    config::program(cmd).is_some_and(|p| config::program_name(p) == "claude")
        && !cmd.contains(|c: char| ";&|<>(){}$`#\n".contains(c))
}

/// O comando já tem um destes argumentos, como `--nome` ou `--nome=valor`?
pub fn has_arg(cmd: &str, args: &[&str]) -> bool {
    cmd.split_whitespace().any(|arg| args.contains(&arg.split('=').next().unwrap_or(arg)))
}

fn can_resume(cmd: &str) -> bool {
    is_claude(cmd) && !has_arg(cmd, &["-r", "--resume", "-c", "--continue", "-p", "--print", "--session-id"])
}

/// O comando que volta para a conversa `id`.
pub fn resume(cmd: &str, id: &str) -> String {
    format!("{} --resume {id}", cmd.trim_end())
}

/// O nome do arquivo vai para o `sh`, então só passa se for mesmo um número de conversa.
fn is_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') && !id.starts_with('-')
}

// ---- leitura ----

/// Pasta do Claude Code.
pub fn root() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => config::expand_home("~/.claude"),
    }
}

/// As últimas conversas fechadas dentro de `base`, da mais nova para a mais antiga.
pub fn last(cmd: &str, base: &Path) -> Vec<Talk> {
    if can_resume(cmd) { read(&root(), base) } else { Vec::new() }
}

/// A conversa está aberta agora, em outra janela?
pub fn is_open(id: &str) -> bool {
    open_ids(&root()).iter().any(|open| open == id)
}

fn read(root: &Path, base: &Path) -> Vec<Talk> {
    let inside = folder(base);
    let mut files: Vec<(SystemTime, PathBuf)> = list(&root.join("projects"))
        .filter(|dir| dir.file_name().is_some_and(|n| starts_with(&n.to_string_lossy(), &inside)))
        .flat_map(|dir| list(&dir))
        .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|path| Some((path.metadata().ok().filter(|m| m.is_file())?.modified().ok()?, path)))
        .collect();
    if files.is_empty() {
        return Vec::new();
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    let open = open_ids(root);
    files
        .into_iter()
        .filter(|(_, path)| !path.file_stem().is_some_and(|id| open.iter().any(|o| id == o.as_str())))
        .take(MAX_TRIES)
        .filter_map(|(when, path)| describe(&path, when))
        .filter(|talk| talk.dir.starts_with(base) && talk.dir.is_dir())
        .take(SHOWN)
        .collect()
}

fn list(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
}

/// O nome que o Claude dá para a pasta de um projeto: tudo o que não é letra nem número vira `-`.
fn folder(dir: &Path) -> String {
    let dash = |c: char| if c.is_ascii_alphanumeric() { c.to_string() } else { "-".repeat(c.len_utf16()) };
    dir.to_string_lossy().chars().map(dash).collect()
}

/// O nome começa com `start`? No Windows a letra do disco pode vir minúscula.
fn starts_with(name: &str, start: &str) -> bool {
    match cfg!(windows) {
        true => name.get(..start.len()).is_some_and(|name| name.eq_ignore_ascii_case(start)),
        false => name.starts_with(start),
    }
}

/// Lê o começo e o fim do arquivo. None se não for uma conversa sua que dê para continuar.
fn describe(path: &Path, when: SystemTime) -> Option<Talk> {
    let id = path.file_stem()?.to_str().filter(|id| is_id(id))?.to_string();
    let home = path.parent()?.file_name()?.to_str()?;
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut part = |from: u64, size: u64| {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from)).ok()?;
        file.by_ref().take(size).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };

    let head = part(0, EDGE)?;
    // no meio da conversa o Claude pode ter entrado numa subpasta: vale a que dá nome à pasta do projeto
    let dir = values(&head, "cwd").map(PathBuf::from).find(|dir| folder(dir) == home).map(sys::usual)?;
    if values(&head, "entrypoint").next().is_some_and(|e| e.starts_with("sdk")) {
        return None; // aberta por um script, não por você
    }
    let name = |end: &[u8]| {
        let last = |key| last_value(end, key).map(|text| clean(&text)).filter(|text| !text.is_empty());
        last("customTitle").or_else(|| last("aiTitle")).or_else(|| last("lastPrompt"))
    };
    let near = if len > EDGE { part(len - EDGE, EDGE)? } else { head };
    let name = match name(&near) {
        None if len > EDGE => name(&part(len.saturating_sub(FAR), FAR)?)?,
        found => found?, // sem nenhuma mensagem sua
    };
    Some(Talk { id, name, dir, when })
}

/// As conversas abertas agora. O Claude deixa um arquivo por processo.
fn open_ids(root: &Path) -> Vec<String> {
    let running = |path: PathBuf| {
        let data = fs::read(&path).ok().filter(|_| path.extension().is_some_and(|e| e == "json"))?;
        // o número do processo pode ter sido reaproveitado: a hora em que ele começou tem que bater
        let start = sys::started(path.file_stem()?.to_str()?)?;
        let same = values(&data, "procStart").next().is_none_or(|s| s == start);
        values(&data, "sessionId").next().filter(|_| same)
    };
    list(&root.join("sessions")).filter_map(running).collect()
}

// ---- texto ----

/// Os textos guardados em `"key":"..."`, sem interpretar o resto: o arquivo pode estar cortado no
/// meio de uma linha. Dentro de uma mensagem as aspas vêm como `\"`, então ela nunca é confundida.
fn values<'a>(bytes: &'a [u8], key: &str) -> impl Iterator<Item = String> + 'a {
    let key = memmem::Finder::new(&pattern(key)).into_owned();
    let mut at = 0;
    std::iter::from_fn(move || {
        at += key.find(&bytes[at..])? + key.needle().len();
        Some(string(&bytes[at..]))
    })
    .flatten()
}

/// O último deles, procurando do fim para o começo.
fn last_value(bytes: &[u8], key: &str) -> Option<String> {
    let key = pattern(key);
    let mut end = bytes.len();
    loop {
        end = memmem::rfind(&bytes[..end], &key)?;
        if let Some(text) = string(&bytes[end + key.len()..]) {
            return Some(text);
        }
    }
}

fn pattern(key: &str) -> Vec<u8> {
    format!("\"{key}\":\"").into_bytes()
}

/// Um texto de JSON até as aspas do fim. None se estiver cortado.
fn string(bytes: &[u8]) -> Option<String> {
    let (mut out, mut i) = (Vec::new(), 0);
    loop {
        match *bytes.get(i)? {
            b'"' => return String::from_utf8(out).ok(),
            b'\\' => {
                i += 1;
                match *bytes.get(i)? {
                    b'n' | b't' | b'r' | b'b' | b'f' => out.push(b' '),
                    b'u' => {
                        let hex = std::str::from_utf8(bytes.get(i + 1..i + 5)?).ok()?;
                        let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?).unwrap_or(' ');
                        out.extend(c.encode_utf8(&mut [0; 4]).as_bytes());
                        i += 4;
                    }
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
        i += 1;
    }
}

/// Uma linha só, sem caracteres de controle nem invisíveis.
fn clean(text: &str) -> String {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    // o bastante para a tela: uma mensagem colada pode ter milhares de linhas
    let text: String = text.chars().take(400).map(|c| if hidden(c) { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";

    #[test]
    fn so_volta_com_o_claude() {
        assert!(can_resume("claude --dangerously-skip-permissions"));
        assert!(can_resume("/usr/bin/claude --model=opus"));
        for cmd in ["codex --yolo", "claude --continue", "claude --resume=x", "claude | tee log", "claude; ls", "", "meu-claude"] {
            assert!(!can_resume(cmd), "{cmd}");
        }
        assert_eq!(resume("claude -x ", A), format!("claude -x --resume {A}"));
        assert!(is_id(A));
        assert!(!is_id("aaaaaaaa-0000-4000-8000-00000000;ls "));
        assert!(!is_id("-aaaaaaa-0000-4000-8000-000000000001"));
    }

    #[test]
    fn ha_quanto_tempo() {
        // meio-dia de um dia qualquer, no horário local
        let (day, _) = local_day(1_797_000_000);
        let noon = (0..86400).map(|s| day * 86400 + s - 43200).find(|t| local_day(*t).0 == day).unwrap() + 43200;
        let ago = |secs: i64| {
            let at = |t: i64| UNIX_EPOCH + Duration::from_secs(t as u64);
            Talk { id: A.into(), name: "x".into(), dir: "/".into(), when: at(noon - secs) }.ago(at(noon))
        };
        assert_eq!([-500, 0, 59].map(ago), ["agora"; 3]);
        assert_eq!([60, 3599, 3600, 86399].map(ago), ["há 1 min", "há 59 min", "há 1 h", "há 23 h"]);
        assert_eq!([24, 35, 37, 6 * 24].map(|h| ago(h * 3600)), ["ontem", "ontem", "há 2 dias", "há 6 dias"]);
        assert_eq!(ago(7 * 86400), local_day(noon - 7 * 86400).1);
    }

    #[test]
    fn textos_do_json() {
        let text = br#"{"a":"\"cwd\":\"nao\"","cwd":"/x \"y\" \u00e7\n","n":1}{"cwd":"2"}{"cwd":"cortad"#;
        assert_eq!(values(text, "cwd").collect::<Vec<_>>(), ["/x \"y\" ç ", "2"]);
        assert_eq!(values(b"", "cwd").count(), 0);
        for end in 0..text.len() {
            // cortado em qualquer ponto
            assert_eq!(values(&text[..end], "cwd").last(), last_value(&text[..end], "cwd"));
        }
        assert_eq!(clean(" oi\u{1b}[31m\u{202e}  mundo\n"), "oi [31m mundo");
    }

    #[test]
    fn as_tres_ultimas_fechadas() {
        let tmp = std::env::temp_dir().join(format!("devtator-conversas-{}", std::process::id()));
        let base = tmp.join("www");
        fs::create_dir_all(base.join("ação/web")).unwrap();
        fs::create_dir_all(tmp.join("sessions")).unwrap();
        let now = SystemTime::now();
        let write = |n: u8, dir: &Path, age: u64, text: String| {
            let id = format!("aaaaaaaa-0000-4000-8000-{n:012}");
            let home = tmp.join("projects").join(folder(dir));
            fs::create_dir_all(&home).unwrap();
            let file = File::create(home.join(format!("{id}.jsonl"))).unwrap();
            fs::write(home.join(format!("{id}.jsonl")), text).unwrap();
            file.set_modified(now - Duration::from_secs(age)).unwrap();
            id
        };
        let dir = base.join("ação");
        let start = |dir: &Path| format!("{{\"cwd\":\"{}\",\"entrypoint\":\"cli\"}}\n", dir.display().to_string().replace('\\', r"\\"));
        let title = |t: &str| format!("{{\"type\":\"ai-title\",\"aiTitle\":\"{t}\"}}\n");
        let big = "x".repeat(300_000);

        let open = write(1, &dir, 10, start(&dir) + &title("aberta"));
        // entrou numa subpasta no meio, e a última linha é enorme
        let first = write(2, &dir, 20, start(&dir) + &start(&dir.join("web")) + &title("velho") + &title("Nome certo") + &big);
        write(3, &dir, 30, start(&dir)); // abriu e não escreveu nada
        write(4, &dir, 31, start(&dir).replace("cli", "sdk-cli") + &title("de um script"));
        write(5, &tmp, 32, start(&tmp) + &title("fora da pasta base"));
        write(6, &base.join("apagada"), 33, start(&base.join("apagada")) + &title("pasta que não existe mais"));
        write(7, &dir, 34, String::new());
        write(8, &dir, 35, "lixo \u{0} {{{".into());
        let second = write(9, &dir, 40, start(&dir) + "{\"type\":\"last-prompt\",\"lastPrompt\":\"arruma\\nisso\"}");
        let third = write(10, &base, 50, start(&base) + &title("na base"));
        write(11, &dir, 60, start(&dir) + &title("a quarta"));

        // aberta: o processo deste teste, que está rodando
        let pid = std::process::id();
        let began = sys::started(&pid.to_string()).unwrap();
        #[cfg(unix)]
        {
            let stat = fs::read_to_string("/proc/self/stat").unwrap();
            assert_eq!(stat.rsplit(')').next().unwrap().split_whitespace().nth(19), Some(&*began));
        }
        let session = |id: &str, began: &str| format!("{{\"pid\":{pid},\"sessionId\":\"{id}\",\"procStart\":\"{began}\"}}");
        fs::write(tmp.join(format!("sessions/{pid}.json")), session(&open, &began)).unwrap();
        fs::write(tmp.join("sessions/lixo.json"), "{").unwrap();

        let got = read(&tmp, &base);
        let brief: Vec<_> = got.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.dir.as_path())).collect();
        assert_eq!(brief, [(&*first, "Nome certo", &*dir), (&*second, "arruma isso", &*dir), (&*third, "na base", &*base)]);

        // o número do processo é o mesmo, mas quem está rodando é outro
        fs::write(tmp.join(format!("sessions/{pid}.json")), session(&open, "1")).unwrap();
        assert_eq!(read(&tmp, &base)[0].name, "aberta");
        assert!(read(&tmp.join("nada"), &base).is_empty());
        fs::remove_dir_all(&tmp).unwrap();
    }

    /// Quanto custa na abertura, com as conversas desta máquina: `cargo test --release mede -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mede_as_conversas() {
        let base = Path::new(config::DEFAULT_BASE);
        let time = |name: &str, run: &mut dyn FnMut() -> usize| {
            let mut all: Vec<_> = (0..200)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let n = run();
                    (start.elapsed(), n)
                })
                .collect();
            all.sort();
            eprintln!("{name}: {:?} (pior {:?}), {} itens", all[100].0, all[199].0, all[100].1);
        };
        time("tudo", &mut || last("claude", base).len());
        time("abertas", &mut || open_ids(&root()).len());
        let files = || list(&root().join("projects")).flat_map(|d| list(&d)).filter(|p| p.extension().is_some_and(|e| e == "jsonl"));
        time("listar", &mut || files().filter(|p| p.metadata().is_ok()).count());
        let mut some: Vec<_> = files().collect();
        some.sort_by_key(|p| std::cmp::Reverse(p.metadata().unwrap().len()));
        time("ler uma", &mut || describe(&some[0], SystemTime::now()).iter().count());
    }
}
