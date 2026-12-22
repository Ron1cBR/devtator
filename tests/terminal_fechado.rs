//! Fechar o terminal encerra o devtator em qualquer tela. Antes ele ficava órfão, em loop, gastando
//! um núcleo inteiro. Ver `use-dev-tty` no Cargo.toml.
//!
//! O outro jeito de gastar um núcleo era segurar uma divisão com o mouse parado.
//!
//! O terminal da sessão também não pode deixar nada para trás.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const OPEN: &[u8] = b"proj\r";
const F2: &[u8] = b"\x1bOQ";
const ESC: &[u8] = b"\x1b";
const HALF_KEY: &[u8] = b"\x1b[";
const F3: &[u8] = b"\x1bOR";
const F4: &[u8] = b"\x1bOS";

fn readable(tty: &File, ms: i32) -> bool {
    let mut fd = libc::pollfd { fd: tty.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: `fd` é local.
    unsafe { libc::poll(&mut fd, 1, ms) > 0 }
}

/// Espera o devtator desenhar e parar.
fn settle(tty: &mut File) {
    let mut buf = [0; 1 << 16];
    let mut ms = 3000;
    while readable(tty, ms) && tty.read(&mut buf).is_ok() {
        ms = 200;
    }
}

/// Abre o devtator num terminal novo e manda as teclas.
fn open(name: &str, keys: &[&[u8]], sighup: bool) -> (File, Child, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("devtator-fecha-{name}-{}", std::process::id()));
    fs::create_dir_all(tmp.join("base/proj")).unwrap();
    fs::create_dir_all(tmp.join("devtator")).unwrap();
    let config = format!("base_dir = \"{}\"\nharness = \"cat\"\n", tmp.join("base").display());
    fs::write(tmp.join("devtator/config.toml"), config).unwrap();

    let (mut master, mut slave) = (0, 0);
    let size = libc::winsize { ws_row: 40, ws_col: 140, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: os ponteiros são de variáveis locais e os fds devolvidos são só nossos.
    let (mut tty, slave) = unsafe {
        assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size), 0);
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        (File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    };
    let mut command = Command::new(env!("CARGO_BIN_EXE_devtator"));
    command.env("XDG_CONFIG_HOME", &tmp).env("SHELL", "/bin/sh").env("TERM", "xterm-256color").current_dir(&tmp);
    command.stdin(slave.try_clone().unwrap()).stdout(slave.try_clone().unwrap()).stderr(slave);
    // SAFETY: só chamadas permitidas entre o fork e o exec.
    unsafe {
        command.pre_exec(move || {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
            if !sighup {
                libc::signal(libc::SIGHUP, libc::SIG_IGN);
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    drop(command); // solta a nossa ponta do terminal
    settle(&mut tty);
    for key in keys {
        tty.write_all(key).unwrap();
        if *key != HALF_KEY {
            settle(&mut tty);
        }
    }
    std::thread::sleep(Duration::from_millis(50));
    assert!(child.try_wait().unwrap().is_none(), "{name}: saiu antes da hora");
    (tty, child, tmp)
}

/// Fecha o terminal e confere que o devtator encerrou.
fn closes(name: &str, keys: &[&[u8]], sighup: bool) {
    let (tty, mut child, tmp) = open(name, keys, sighup);
    drop(tty);
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(5) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{name}: continuou rodando com o terminal fechado");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::remove_dir_all(&tmp).unwrap();
}

/// Tempo de processador gasto até agora, em centésimos de segundo.
fn ticks(child: &Child) -> u64 {
    let stat = fs::read_to_string(format!("/proc/{}/stat", child.id())).unwrap();
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
}

/// O botão do mouse fica apertado na divisão, sem arrastar. No segundo caso, o menu abre no meio.
#[test]
fn divisao_segurada_nao_gasta_processador() {
    const PRESS: &[u8] = b"\x1b[<0;71;20M"; // metade das 140 colunas
    const DRAG: &[u8] = b"\x1b[<32;61;20M";
    const BAR: &[u8] = b"\x1b[<0;100;21M"; // metade das 39 linhas embaixo do header
    const BAR_DRAG: &[u8] = b"\x1b[<32;100;30M";
    for (name, keys) in [
        ("divisao", &[OPEN, F3, PRESS][..]),
        ("divisao-arrastada", &[OPEN, F3, PRESS, DRAG]),
        ("divisao-menu", &[OPEN, F3, PRESS, F2]),
        ("barra", &[OPEN, F3, F4, BAR]),
        ("barra-arrastada", &[OPEN, F3, F4, BAR, BAR_DRAG]),
        ("terminal-escondido", &[OPEN, F4, b"sleep 60\r", F4]),
        ("terminal-surdo", &[OPEN, F4, b"exec sleep 60 <&- >&- 2>&-\r"]),
    ] {
        let (tty, mut child, tmp) = open(name, keys, true);
        let before = ticks(&child);
        std::thread::sleep(Duration::from_millis(500));
        let spent = ticks(&child) - before;
        drop(tty);
        child.wait().unwrap();
        fs::remove_dir_all(&tmp).unwrap();
        assert!(spent < 15, "{name}: gastou {spent} de 50 centésimos parado");
    }
}

#[test]
fn na_busca() {
    closes("busca", &[], true);
    closes("busca-sem-sighup", &[], false);
    closes("busca-menu", &[ESC], false);
}

#[test]
fn na_sessao() {
    closes("sessao", &[OPEN], true);
    closes("sessao-sem-sighup", &[OPEN], false);
}

#[test]
fn na_sessao_com_o_menu() {
    closes("menu", &[OPEN, F2], true);
    closes("menu-sem-sighup", &[OPEN, F2], false);
}

#[test]
fn no_meio_de_uma_tecla() {
    closes("meia-tecla", &[OPEN, F2, HALF_KEY], true);
}

/// Os processos filhos do devtator que ainda não foram recolhidos.
fn children(child: &Child) -> usize {
    let pid = child.id();
    fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap().split_whitespace().count()
}

#[test]
fn com_o_terminal_aberto() {
    closes("terminal", &[OPEN, F4], true);
    closes("terminal-sem-sighup", &[OPEN, F4, b"sleep 60\r"], false);
}

/// O que roda no terminal da sessão acaba junto com a janela.
#[test]
fn fechar_nao_deixa_nada_rodando() {
    let (tty, mut child, tmp) = open("orfao", &[OPEN, F4, b"echo $$ > pid; exec sleep 60\r"], true);
    let pid = fs::read_to_string(tmp.join("base/proj/pid")).unwrap();
    let alive = || PathBuf::from(format!("/proc/{}", pid.trim())).exists();
    assert!(alive());
    drop(tty);
    child.wait().unwrap();
    let start = Instant::now();
    while alive() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(), "o sleep continuou rodando");
    fs::remove_dir_all(&tmp).unwrap();
}

/// Cada `exit` fecha o shell, e o próximo F4 abre outro.
#[test]
fn exit_recolhe_o_shell() {
    let (tty, mut child, tmp) = open("exit", &[OPEN, F4, b"exit\r", F4, b"exit\r"], true);
    assert_eq!(children(&child), 1); // só o harness
    drop(tty);
    child.wait().unwrap();
    fs::remove_dir_all(&tmp).unwrap();
}
