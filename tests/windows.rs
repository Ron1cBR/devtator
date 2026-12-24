//! O que o `terminal_fechado.rs` confere no Linux, no Windows: fechar a janela encerra tudo, parado ele
//! não gasta processador, e mudar o tamanho da janela não quebra nenhuma tela.
//!
//! O devtator abre num ConPTY, como no Windows Terminal, e os testes olham o que apareceria na tela.
#![cfg(windows)]

#[path = "../src/sys/conpty.rs"]
#[allow(dead_code)]
mod conpty;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use conpty::{Launch, Program};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

const OPEN: &str = "proj\r";
/// No formato do Windows Terminal. Um ESC solto o console junta com a tecla seguinte.
const ESC: &str = "\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_";
const F2: &str = "\x1bOQ";
const F3: &str = "\x1bOR";
const F4: &str = "\x1bOS";
const F6: &str = "\x1b[17~";
const DOWN: &str = "\x1b[B";
const ENTER: &str = "\r";
/// Um programa que não acaba sozinho.
const LONG: &str = "ping -n 60 127.0.0.1 >nul\r";

/// O devtator aberto num terminal de mentira.
struct Dev {
    term: Program,
    screen: vt100::Parser,
    out: Vec<u8>,
    tmp: PathBuf,
}

impl Dev {
    /// `shell` é o do F4. Abre na busca, com a pasta `proj` à vista.
    fn open(name: &str, harness: &str, shell: &str) -> Self {
        // o Claude Code liga isto para os programas dele, e esconderia o erro de `nada_do_projeto_roda`
        // SAFETY: no Windows mudar uma variável é seguro com outras threads.
        unsafe { std::env::remove_var("NoDefaultCurrentDirectoryInExePath") };
        let tmp = std::env::temp_dir().join(format!("devtator-janela-{name}-{}", std::process::id()));
        fs::create_dir_all(tmp.join("base/proj")).unwrap();
        fs::create_dir_all(tmp.join("devtator")).unwrap();
        fs::create_dir_all(tmp.join("bin")).unwrap();
        let base = tmp.join("base").display().to_string().replace('\\', "/");
        fs::write(tmp.join("devtator/config.toml"), format!("base_dir = \"{base}\"\nharness = \"{harness}\"\n")).unwrap();

        let mut path = OsString::from(tmp.join("bin"));
        path.push(";");
        path.push(std::env::var_os("PATH").unwrap());
        let env: [(&str, &OsStr); 4] = [
            ("XDG_CONFIG_HOME", tmp.as_os_str()),
            ("SHELL", shell.as_ref()),
            ("PATH", &path),
            // copiar vai para o terminal de teste, e não para a sua área de transferência
            ("SSH_CONNECTION", "teste".as_ref()),
        ];
        let launch =
            Launch { program: Some(env!("CARGO_BIN_EXE_devtator").as_ref()), line: "devtator".as_ref(), dir: &tmp, env: &env };
        let term = Program::open(&launch, 140, 40).unwrap();
        let mut dev = Self { term, screen: vt100::Parser::default(), out: Vec::new(), tmp };
        dev.screen.screen_mut().set_size(size(40), size(140));
        dev.until("a busca", |text| text.contains("proj"));
        dev
    }

    /// Abre e manda as teclas, esperando a tela parar depois de cada uma.
    fn with(name: &str, keys: &[&str]) -> Self {
        // sem nada escrito: o ConPTY não guarda o que sai da tela quando a janela encolhe
        let mut dev = Self::open(name, "cmd /k prompt $s", "cmd");
        for key in keys {
            assert!(dev.term.exit_status().is_none(), "{name}: saiu antes da hora");
            dev.press(key);
        }
        dev
    }

    /// Lê o que já chegou, sem esperar.
    fn drain(&mut self) -> bool {
        let (mut buf, mut any) = (vec![0; 1 << 16], false);
        while let Ok(n @ 1..) = self.term.read(&mut buf) {
            // o ConPTY pergunta que terminal é este, e espera a resposta
            if buf[..n].windows(3).any(|w| w == b"\x1b[c") {
                self.term.write_all(b"\x1b[?61c").unwrap();
            }
            self.screen.process(&buf[..n]);
            self.out.extend(&buf[..n]);
            any = true;
        }
        any
    }

    /// Espera a tela parar de mudar.
    fn settle(&mut self) {
        let (start, mut last) = (Instant::now(), Instant::now());
        while last.elapsed() < Duration::from_millis(250) && start.elapsed() < Duration::from_secs(4) {
            if self.drain() {
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn press(&mut self, key: &str) {
        self.term.write_all(key.as_bytes()).unwrap();
        self.settle();
    }

    /// Quantos níveis do protocolo novo de teclado estão ligados no terminal.
    fn new_keys(&self) -> i32 {
        let out = String::from_utf8_lossy(&self.out);
        out.split("\x1b[").map(|part| part.starts_with(">1u") as i32 - part.starts_with("<1u") as i32).sum()
    }

    /// O Esc como o Windows Terminal manda.
    fn esc(&mut self) {
        self.press(if self.new_keys() > 0 { "\x1b[27u" } else { ESC });
    }

    fn text(&self) -> String {
        let screen = self.screen.screen();
        screen.rows(0, screen.size().1.get()).map(|line| line.trim_end().to_string() + "\n").collect()
    }

    fn until(&mut self, what: &str, done: impl Fn(&str) -> bool) {
        let start = Instant::now();
        while !done(&self.text()) {
            assert!(start.elapsed() < Duration::from_secs(20), "não apareceu {what}:\n{}", self.text());
            self.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        self.settle();
    }

    fn resize(&mut self, (rows, cols): (u16, u16)) {
        self.screen.screen_mut().set_size(size(rows), size(cols));
        self.term.resize(cols, rows);
    }

    /// Espera até `count` processos no terminal, contando o devtator e os ConPTY dele.
    fn processes(&mut self, count: u32) -> bool {
        let start = Instant::now();
        while self.term.processes() != count && start.elapsed() < Duration::from_secs(8) {
            self.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        self.term.processes() == count
    }

    /// Fecha a janela e confere que nada continuou rodando.
    fn close(mut self, name: &str) {
        self.term.hang_up();
        let ended = self.processes(0);
        let left = self.term.processes();
        assert!(ended, "{name}: {left} processos continuaram rodando com a janela fechada");
        drop(self.term);
        fs::remove_dir_all(&self.tmp).unwrap();
    }

    /// Tempo de processador gasto até agora.
    fn spent(&self) -> Duration {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let [mut created, mut ended, mut kernel, mut user] = [zero; 4];
        // SAFETY: as variáveis são locais, e o handle é fechado aqui mesmo.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, self.term.pid);
            assert!(!process.is_null());
            assert_ne!(GetProcessTimes(process, &mut created, &mut ended, &mut kernel, &mut user), 0);
            CloseHandle(process);
        }
        let time = |t: FILETIME| Duration::from_nanos(((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) * 100);
        time(kernel) + time(user)
    }
}

fn size(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}

/// Roda os casos ao mesmo tempo e conta os que falharam.
fn all<T: Sync>(cases: &[T], run: impl Fn(&T) + Sync) {
    std::thread::scope(|s| {
        let all: Vec<_> = cases.iter().map(|case| s.spawn(|| run(case))).collect();
        assert_eq!(all.into_iter().filter_map(|t| t.join().err()).count(), 0, "casos que falharam");
    });
}

#[test]
fn fechar_a_janela_encerra_tudo() {
    let cases = [
        ("na-busca", &[][..]),
        ("no-menu", &[ESC]),
        ("na-sessao", &[OPEN]),
        ("na-sessao-com-o-menu", &[OPEN, F2]),
        ("no-meio-de-uma-tecla", &[OPEN, "\x1b["]),
        ("com-o-diff", &[OPEN, F3]),
        ("com-o-terminal", &[OPEN, F4]),
        ("com-algo-rodando", &[OPEN, F4, LONG, F6, ENTER, LONG]),
    ];
    all(&cases, |(name, keys)| Dev::with(name, keys).close(name));
}

/// Pelo menu também: o `quit` espera quem está saindo, e não deixa ninguém para trás.
#[test]
fn quit_encerra_tudo() {
    let mut dev = Dev::with("quit", &[OPEN, F4, LONG, F2, "\x1b[A", ENTER]);
    assert!(dev.processes(0), "{} processos continuaram rodando", dev.term.processes());
    dev.close("quit");
}

/// Os casos parados. Em alguns o botão do mouse fica apertado.
#[test]
fn parado_nao_gasta_processador() {
    let cases = [
        ("sessao", &[OPEN][..]),
        ("sessao-menu", &[OPEN, F2]),
        ("divisao", &[OPEN, F3, "\x1b[<0;71;20M"]), // metade das 140 colunas
        ("divisao-arrastada", &[OPEN, F3, "\x1b[<0;71;20M", "\x1b[<32;61;20M"]),
        ("terminal-escondido", &[OPEN, F4, LONG, F4]),
        ("selecao-segurada", &[OPEN, F4, "dir C:\\Windows\r", "\x1b[<0;80;9M", "\x1b[<32;90;4M"]),
        ("caminho-do-diff", &[OPEN, F3, "\x1b[1;2R"]),
        ("depois-do-exit", &[OPEN, F4, "exit\r"]),
    ];
    all(&cases, |(name, keys)| {
        let mut dev = Dev::with(name, keys);
        let before = dev.spent();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            dev.drain();
            std::thread::sleep(Duration::from_millis(20));
        }
        let spent = dev.spent() - before;
        dev.close(name);
        assert!(spent < Duration::from_millis(200), "{name}: gastou {spent:?} em 1 s parado");
    });
}

/// Maximizar a janela manda vários tamanhos seguidos, e um deles pode chegar no meio de um quadro.
#[test]
fn mudar_de_tamanho_sem_parar() {
    const SIZES: [(u16, u16); 8] = [(49, 168), (24, 80), (60, 210), (5, 20), (40, 140), (1, 1), (30, 77), (12, 100)];
    const NOISE: &str = "for /l %i in (1,1,1000000) do @echo barulho\r";
    let cases = [
        ("janela-busca", &[][..], ""),
        ("janela-menu", &[ESC], ""),
        ("janela-options", &[ESC, ENTER], ""),
        ("janela-diff", &[OPEN, F3], ""),
        ("janela-sessao-menu", &[OPEN, F2], ""),
        ("janela-divisoes", &[OPEN, F3, F4, F6, ENTER, F6, DOWN, ENTER], NOISE),
    ];
    all(&cases, |(name, keys, noise)| {
        let mut dev = Dev::with(name, keys);
        // o que os shells mostram muda com o tamanho: neles, só o header tem que voltar igual
        let part = |dev: &Dev| match noise.is_empty() {
            true => dev.text().replace('█', " ").lines().map(|l| l.trim_end().to_string() + "\n").collect(),
            false => dev.text().lines().next().unwrap().to_string(),
        };
        if keys.contains(&F3) {
            dev.until("a resposta do git", |text| text.contains("repositório"));
        }
        let before = part(&dev);
        dev.term.write_all(noise.as_bytes()).unwrap();
        for i in 0..300_u64 {
            dev.resize(SIZES[(i * 5 % 8) as usize]);
            std::thread::sleep(Duration::from_micros(i * 137 % 3000));
            dev.drain();
            assert!(dev.term.exit_status().is_none(), "{name}: quebrou na mudança {i}");
        }
        dev.resize((40, 140));
        let start = Instant::now();
        while part(&dev) != before {
            assert!(start.elapsed() < Duration::from_secs(10), "{name}: a tela ficou diferente\n{before}\n---\n{}", part(&dev));
            dev.drain();
            std::thread::sleep(Duration::from_millis(5));
        }
        dev.close(name);
    });
}

/// Cada `exit` fecha o shell, e o próximo F4 abre outro.
#[test]
fn exit_recolhe_o_shell() {
    let mut dev = Dev::with("exit", &[OPEN]);
    let before = dev.term.processes();
    for _ in 0..2 {
        dev.press(F4);
        assert!(dev.term.processes() > before);
        dev.press("exit\r");
        assert!(dev.processes(before), "o shell continuou rodando");
    }
    dev.close("exit");
}

/// O novo terminal abre na pasta do que foi dividido, e soltar o mouse copia.
#[test]
fn divide_na_mesma_pasta_e_copia() {
    // no PowerShell o `cd` não muda a pasta do processo: quem avisa é o prompt
    all(&["cmd", "powershell"], |shell| {
        let name = format!("copia-{shell}");
        let mut dev = Dev::open(&name, "cmd /k", shell);
        let sub = |text: &str| text.contains("sub>");
        dev.press(OPEN);
        dev.press(F4);
        dev.until("o shell", |text| text.matches("proj>").count() == 2);
        assert_eq!(dev.text().contains("PS "), *shell == "powershell", "abriu outro shell:\n{}", dev.text());
        dev.press("mkdir sub\r");
        dev.press("cd sub\r");
        dev.until("a pasta nova", sub);
        dev.press(F6);
        dev.press(ENTER);
        dev.until("o segundo shell", |text| text.replace("cd sub", "").matches("sub").count() >= 2);
        dev.press("cls\r");
        dev.press("echo sudo-apt\r");
        let at = |text: &str| {
            let (y, line) = text.lines().enumerate().find(|(_, l)| l.contains("sudo-apt") && !l.contains("echo"))?;
            Some((line[..line.find("sudo-apt")?].chars().count() + 1, y + 1))
        };
        dev.until("o que o echo escreveu", |text| at(text).is_some());
        let (x, y) = at(&dev.text()).unwrap();
        dev.press(&format!("\x1b[<0;{x};{y}M"));
        dev.press(&format!("\x1b[<32;{};{y}M", x + 7));
        dev.out.clear();
        dev.press(&format!("\x1b[<0;{};{y}m", x + 7));
        let out = String::from_utf8_lossy(&dev.out).into_owned();
        assert!(out.contains("\x1b]52;c;c3Vkby1hcHQ=\x07"), "{name}: não copiou `sudo-apt`: {out:?}");
        dev.close(&name);
    });
}

/// Sair do programa sai do devtator, com o mesmo código e com o fim do que ele escreveu na tela.
#[test]
fn devolve_o_codigo_de_saida() {
    let mut dev = Dev::open("codigo", "cmd /c echo tchau& exit 7", "cmd");
    dev.press(OPEN);
    let start = Instant::now();
    while dev.term.exit_status().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10), "não saiu:\n{}", dev.text());
        dev.drain();
    }
    assert_eq!(dev.term.exit_status().unwrap().code(), Some(7));
    dev.until("a despedida", |text| text.contains("tchau"));
    dev.close("codigo");
}

/// O harness instalado pelo npm é um `.cmd`. O que tiver o mesmo nome dentro do projeto não roda.
#[test]
fn abre_o_cmd_do_path_e_nao_o_do_projeto() {
    let mut dev = Dev::open("npm", "minha-ia --modelo x", "cmd");
    fs::write(dev.tmp.join("bin/minha-ia.cmd"), "@echo CERTO %*\r\n@pause\r\n").unwrap();
    fs::write(dev.tmp.join("base/proj/minha-ia.cmd"), "@echo ERRADO\r\n@pause\r\n").unwrap();
    dev.press(OPEN);
    dev.until("o programa", |text| text.contains("CERTO --modelo x") || text.contains("ERRADO"));
    assert!(!dev.text().contains("ERRADO"), "{}", dev.text());
    dev.close("npm");
}

/// Nem os programas que o `.cmd` chama, como o `node`, nem os de depois do `&&`.
#[test]
fn nada_do_projeto_roda() {
    let mut dev = Dev::open("projeto", "cmd /c ver && minha-ia", "cmd");
    fs::write(dev.tmp.join("bin/minha-ia.cmd"), "@call meu-node\r\n@pause\r\n").unwrap();
    fs::write(dev.tmp.join("bin/meu-node.cmd"), "@echo CERTO\r\n").unwrap();
    for name in ["minha-ia.cmd", "meu-node.cmd"] {
        fs::write(dev.tmp.join("base/proj").join(name), "@echo ERRADO\r\n@pause\r\n").unwrap();
    }
    dev.press(OPEN);
    dev.until("o programa", |text| text.contains("CERTO") || text.contains("ERRADO"));
    assert!(!dev.text().contains("ERRADO"), "{}", dev.text());
    dev.close("projeto");
}

/// O Claude liga o protocolo novo de teclado. Com ele o Esc chega como `ESC [ 27 u`, que o crossterm não
/// entende no Windows, e não dava para sair do menu.
#[test]
fn esc_volta_com_o_teclado_novo() {
    let mut dev = Dev::open("teclado", "cmd /k prompt $e[$g1u$s", "cmd");
    dev.press(OPEN);
    assert_eq!(dev.new_keys(), 1, "o harness não ligou o protocolo: {:?}", String::from_utf8_lossy(&dev.out));

    dev.press(F2);
    dev.press(ENTER);
    dev.until("options", |text| text.contains("pasta base"));
    dev.esc();
    dev.until("o menu", |text| !text.contains("pasta base") && text.contains("esc continuar"));
    dev.esc();
    dev.until("a sessão", |text| !text.contains("esc continuar"));
    assert_eq!(dev.new_keys(), 1, "o harness ficou sem o protocolo");

    // o campo da pasta do diff, com o teclado no harness
    dev.press(F3);
    dev.press("\x1b[1;2R");
    dev.press("xyz");
    dev.until("o campo", |text| text.contains("xyz"));
    assert_eq!(dev.new_keys(), 0);
    dev.esc();
    dev.until("o diff", |text| !text.contains("xyz"));
    assert_eq!(dev.new_keys(), 1);

    // o shell não pediu o protocolo, e o menu dele não pode ligar
    dev.press(F4);
    dev.until("o shell", |text| text.contains("proj>"));
    assert_eq!(dev.new_keys(), 0);
    dev.press(F6);
    dev.until("o menu do terminal", |text| text.contains("ampliar"));
    dev.esc();
    dev.until("a sessão", |text| !text.contains("ampliar"));
    // dividir troca o teclado de dono com o menu ainda aberto
    dev.press(F6);
    dev.press(ENTER);
    dev.until("o segundo shell", |text| text.matches("proj>").count() == 2);
    assert_eq!(dev.new_keys(), 0);
    dev.press("\x1b[15~"); // F5: volta para o harness
    assert_eq!(dev.new_keys(), 1, "ligou o protocolo mais de uma vez, ou nenhuma");
    dev.close("teclado");
}

/// Uma tecla como o Windows Terminal manda para o console: apertou e soltou.
fn record(key: u16, unit: u16, held: u32) -> String {
    format!("\x1b[{key};0;{unit};1;{held};1_\x1b[{key};0;{unit};0;{held};1_")
}

/// O AltGr chega como Ctrl+Alt, e o Ctrl+Espaço como um zero.
#[test]
fn altgr_e_ctrl_espaco() {
    let ask = "powershell -NoProfile -Command $k = [Console]::ReadKey($true); echo tecla=$([int]$k.KeyChar)$($k.Modifiers); sleep 60";
    let mut dev = Dev::open("altgr", ask, "cmd");
    fs::create_dir_all(dev.tmp.join("base/çaçá")).unwrap();
    dev.press(&record(0, 'ç' as u16, 0x9));
    dev.until("a busca com ç", |text| text.contains("ç█"));
    dev.press(ESC);
    dev.press(OPEN);
    std::thread::sleep(Duration::from_secs(2)); // o PowerShell ainda está abrindo
    dev.press(&record(50, 0, 0x8));
    dev.until("o Ctrl+Espaço", |text| text.contains("tecla=0"));
    dev.close("altgr");
}

/// Quando a tela cresce o ConPTY redesenha o que estava nela, e não pode ser por cima do histórico.
#[test]
fn o_historico_continua_inteiro() {
    let mut dev = Dev::with("historico", &[OPEN, "for /l %i in (1,1,60) do @echo linha-%i-fim\r"]);
    dev.until("a última linha", |text| text.contains("linha-60-fim"));
    for size in [(12, 140), (40, 140), (20, 90), (40, 140)] {
        dev.resize(size);
        dev.settle();
    }
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..20 {
        let text = dev.text();
        seen.extend(text.split("linha-").filter_map(|part| part.split_once("-fim")?.0.parse::<u32>().ok()));
        dev.press("\x1b[<64;10;10M");
    }
    assert_eq!(seen, (1..=60).collect(), "faltam linhas");
    dev.close("historico");
}

/// Abrir o projeto com o mouse não pode fazer o primeiro clique num menu se perder.
#[test]
fn o_primeiro_clique_vale() {
    let mut dev = Dev::open("clique", "cmd /k prompt $s", "cmd");
    let text = dev.text();
    let (line, row) = text.lines().enumerate().filter(|(_, row)| row.contains("proj")).last().unwrap();
    let (line, col) = (line + 1, row.chars().count());
    dev.term.write_all(format!("\x1b[<0;{col};{line}M").as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    dev.press(&format!("\x1b[<0;{col};{line}m"));
    dev.until("a sessão", |text| text.contains("terminal F4"));

    dev.press(F2);
    dev.until("o menu", |text| text.contains("esc continuar"));
    let text = dev.text();
    let (line, row) = text.lines().enumerate().find(|(_, row)| row.contains("┌┬┐")).expect("a palavra quit");
    let (line, col) = (line + 2, row.chars().position(|c| c == '┬').unwrap());
    dev.press(&format!("\x1b[<35;{col};{line}M"));
    dev.press(&format!("\x1b[<0;{col};{line}M"));
    dev.press(&format!("\x1b[<0;{col};{line}m"));
    assert!(dev.processes(0), "o primeiro clique não valeu:\n{}", dev.text());
    dev.close("clique");
}
