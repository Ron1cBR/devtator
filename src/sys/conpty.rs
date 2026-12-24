//! Um programa num pseudo-terminal do Windows (ConPTY).
//!
//! O Windows não tem um `poll` para os canais do ConPTY: cada programa tem uma thread que lê a saída
//! e outra que manda as teclas, e todas acordam o loop pelo mesmo evento.
//!
//! Este arquivo não usa nada do resto do devtator: os testes de integração também abrem ele.

use std::collections::VecDeque;
use std::ffi::{OsStr, c_void};
use std::io::{self, PipeReader, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
    QueryInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_BASIC_INFORMATION,
    PROCESS_INFORMATION, RegisterWaitForSingleObject, STARTF_USESTDHANDLES, STARTUPINFOEXW, SetEvent,
    TerminateProcess, UnregisterWaitEx, UpdateProcThreadAttribute, WT_EXECUTEINWAITTHREAD, WT_EXECUTEONLYONCE,
    WaitForSingleObject,
};

/// Quanto guardar de uma saída que ainda não foi lida. Depois disso o programa espera.
const MAX_HELD: usize = 1 << 20;

// ---- acordar o loop ----

/// O evento que acorda o loop. Um só para tudo: quem acorda olha o que mudou.
pub fn wake_event() -> HANDLE {
    static EVENT: OnceLock<usize> = OnceLock::new();
    // SAFETY: sem nome e sem ajustes. Vale até o fim do processo.
    *EVENT.get_or_init(|| unsafe { CreateEventW(null(), 0, 0, null()) } as usize) as HANDLE
}

pub fn wake() {
    // SAFETY: o evento nunca é fechado.
    unsafe { SetEvent(wake_event()) };
}

/// Algum programa terminou desde a última olhada.
pub static ENDED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn ended(_: *mut c_void, _: bool) {
    ENDED.store(true, Ordering::Release);
    wake();
}

// ---- a saída ----

#[derive(Default)]
struct Held {
    bytes: VecDeque<u8>,
    /// Não vem mais nada.
    closed: bool,
    /// Ninguém mais vai ler: o que chegar é jogado fora.
    unread: bool,
}

/// O que o programa escreveu e o loop ainda não leu.
#[derive(Default)]
pub struct Output {
    held: Mutex<Held>,
    room: Condvar,
}

impl Output {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Há algo para ler, ou o aviso de que acabou?
    pub fn ready(&self) -> bool {
        let held = self.lock();
        held.closed || !held.bytes.is_empty()
    }

    fn collect(&self, mut pipe: PipeReader) {
        let mut buf = vec![0; 1 << 16];
        while let Ok(n @ 1..) = pipe.read(&mut buf) {
            let mut held = self.lock();
            while held.bytes.len() > MAX_HELD && !held.unread {
                held = self.room.wait(held).unwrap_or_else(PoisonError::into_inner);
            }
            if !held.unread {
                held.bytes.extend(&buf[..n]);
                drop(held);
                wake();
            }
        }
        self.lock().closed = true;
        wake();
    }
}

// ---- o programa ----

/// O que rodar: o programa (None = o primeiro da linha), a linha de comando inteira, a pasta e o que
/// muda nas variáveis de ambiente.
pub struct Launch<'a> {
    pub program: Option<&'a Path>,
    pub line: &'a OsStr,
    pub dir: &'a Path,
    pub env: &'a [(&'a str, &'a OsStr)],
}

pub struct Program {
    /// Zero = já fechado.
    console: AtomicIsize,
    process: OwnedHandle,
    /// O número do processo. Só os testes usam.
    #[allow(dead_code)]
    pub pid: u32,
    /// Só conta quantos processos ainda rodam. Fechar não encerra ninguém: uma janela aberta pelo
    /// terminal continua viva.
    job: OwnedHandle,
    waiter: HANDLE,
    output: Arc<Output>,
    keys: Sender<Vec<u8>>,
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD { X: cols.min(i16::MAX as u16) as i16, Y: rows.min(i16::MAX as u16) as i16 }
}

/// As variáveis daqui, com as de `extra` no lugar das que já existem.
fn environment(extra: &[(&str, &OsStr)]) -> Vec<u16> {
    let mut block = Vec::new();
    let mut add = |key: &OsStr, value: &OsStr| {
        block.extend(key.encode_wide().chain([b'=' as u16]).chain(value.encode_wide()).chain([0]));
    };
    for (key, value) in std::env::vars_os().filter(|(key, _)| !extra.iter().any(|(k, _)| key.eq_ignore_ascii_case(k))) {
        add(&key, &value);
    }
    extra.iter().for_each(|(key, value)| add(key.as_ref(), value));
    block.push(0);
    block
}

impl Program {
    pub fn open(launch: &Launch, cols: u16, rows: u16) -> io::Result<Self> {
        let (its_input, mut our_input) = io::pipe()?;
        let (our_output, its_output) = io::pipe()?;
        let mut console: HPCON = 0;
        // SAFETY: os canais estão abertos, e o ConPTY faz uma cópia deles.
        let result = unsafe {
            CreatePseudoConsole(coord(cols, rows), its_input.as_raw_handle(), its_output.as_raw_handle(), 0, &mut console)
        };
        if result < 0 {
            return Err(io::Error::other(format!("o Windows não abriu o pseudo-terminal (0x{result:08x})")));
        }
        drop((its_input, its_output));

        let output = Arc::new(Output::default());
        let to = output.clone();
        // a saída é lida desde já: fechar o ConPTY pode esperar por isso
        std::thread::spawn(move || to.collect(our_output));
        let started = start(launch, console).inspect_err(|_| close(console));
        let (process, job, pid) = started?;

        let mut waiter = null_mut();
        // SAFETY: o processo está aberto, e `ended` só mexe no que nunca é liberado.
        unsafe {
            RegisterWaitForSingleObject(
                &mut waiter,
                process.as_raw_handle(),
                Some(ended),
                null(),
                INFINITE,
                WT_EXECUTEONLYONCE | WT_EXECUTEINWAITTHREAD,
            )
        };
        let (keys, typed) = channel::<Vec<u8>>();
        // em outra thread: o ConPTY pode demorar para ler, e o loop não pode parar
        std::thread::spawn(move || {
            while let Ok(bytes) = typed.recv() {
                if our_input.write_all(&bytes).is_err() {
                    return;
                }
            }
        });
        Ok(Self { console: AtomicIsize::new(console), process, pid, job, waiter, output, keys })
    }

    /// Muda o tamanho. O ConPTY avisa o programa.
    pub fn resize(&self, cols: u16, rows: u16) {
        let console = self.console.load(Ordering::Relaxed);
        if console != 0 {
            // SAFETY: o ConPTY está aberto.
            unsafe { ResizePseudoConsole(console, coord(cols, rows)) };
        }
    }

    pub fn output(&self) -> Arc<Output> {
        self.output.clone()
    }

    /// Fecha o pseudo-terminal. O Windows avisa quem estiver nele, como faz ao fechar uma janela, e o
    /// que ainda faltava escrever chega antes do fim.
    pub fn hang_up(&self) {
        let console = self.console.swap(0, Ordering::Relaxed);
        if console != 0 {
            close(console);
        }
    }

    pub fn kill(&self) {
        // SAFETY: o processo é nosso e está aberto.
        unsafe { TerminateProcess(self.process.as_raw_handle(), 1) };
    }

    /// None enquanto ele roda.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        let mut code = 0;
        // SAFETY: o processo está aberto e `code` é local.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_OBJECT_0 {
                return None;
            }
            GetExitCodeProcess(self.process.as_raw_handle(), &mut code);
        }
        Some(ExitStatus::from_raw(code))
    }

    /// Quantos processos rodam nele, contando o próprio programa.
    pub fn processes(&self) -> u32 {
        // SAFETY: zeros são um valor válido, e o tamanho é o do tipo.
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            );
            info.ActiveProcesses
        }
    }

    /// A pasta em que ele está agora, lida da memória dele: o Windows não tem outro jeito de perguntar.
    pub fn dir(&self) -> Option<PathBuf> {
        // o começo do PEB e dos parâmetros do processo, num Windows de 64 bits
        const PARAMETERS: usize = 0x20;
        const DIRECTORY: usize = 0x38;
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct Text {
            bytes: u16,
            room: u16,
            at: usize,
        }
        let process = self.process.as_raw_handle();
        let read = |at: usize, to: *mut c_void, size: usize| {
            // SAFETY: quem chama garante que `to` tem `size` bytes. O endereço é do outro processo, e um
            // que não vale só faz a leitura falhar.
            unsafe { ReadProcessMemory(process, at as *const c_void, to, size, null_mut()) != 0 }
        };
        // SAFETY: zeros são um valor válido, e o tamanho é o do tipo.
        let peb = unsafe {
            let mut info: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
            let size = size_of_val(&info) as u32;
            let status = NtQueryInformationProcess(process, ProcessBasicInformation, (&raw mut info).cast(), size, null_mut());
            (status >= 0).then_some(info.PebBaseAddress as usize).filter(|at| *at != 0)?
        };
        let (mut parameters, mut text) = (0_usize, Text::default());
        if !read(peb + PARAMETERS, (&raw mut parameters).cast(), size_of::<usize>())
            || !read(parameters + DIRECTORY, (&raw mut text).cast(), size_of::<Text>())
        {
            return None;
        }
        let mut path = vec![0_u16; text.bytes as usize / 2];
        read(text.at, path.as_mut_ptr().cast(), path.len() * 2)
            .then(|| PathBuf::from(std::ffi::OsString::from_wide(&path)).components().collect())
    }
}

/// Numa thread: antes do Windows 11 24H2, fechar espera todos os programas saírem.
fn close(console: HPCON) {
    // SAFETY: quem chama deixa de usar o ConPTY.
    std::thread::spawn(move || unsafe { ClosePseudoConsole(console) });
}

/// Cria o processo dentro do ConPTY: (processo, grupo, número).
fn start(launch: &Launch, console: HPCON) -> io::Result<(OwnedHandle, OwnedHandle, u32)> {
    let program = launch.program.map(wide);
    let (mut line, dir, env) = (wide(launch.line), wide(launch.dir), environment(launch.env));
    // SAFETY: tudo o que os ponteiros apontam vive até o fim da função, e a lista de atributos tem o
    // tamanho que o Windows pediu. Os handles devolvidos são só nossos.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        check((!job.is_null()) as i32)?;
        let job = OwnedHandle::from_raw_handle(job);
        let jobs = [job.as_raw_handle()];

        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
        let mut attributes = vec![0_usize; size.div_ceil(size_of::<usize>())];
        let list = attributes.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 2, 0, &mut size))?;
        let set = |what: u32, value: *const c_void, size: usize| {
            check(UpdateProcThreadAttribute(list, 0, what as usize, value, size, null_mut(), null()))
        };
        let created = set(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, console as *const c_void, size_of::<HPCON>())
            .and_then(|()| set(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_ptr().cast(), size_of_val(&jobs)))
            .and_then(|()| {
                let mut info: STARTUPINFOEXW = std::mem::zeroed();
                info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                // sem isto, com a nossa saída desviada, o programa escreveria nela e não no ConPTY
                info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                info.lpAttributeList = list;
                let mut process: PROCESS_INFORMATION = std::mem::zeroed();
                check(CreateProcessW(
                    program.as_ref().map_or(null(), |p| p.as_ptr()),
                    line.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                    env.as_ptr().cast(),
                    dir.as_ptr(),
                    &info.StartupInfo,
                    &mut process,
                ))
                .map(|()| process)
            });
        DeleteProcThreadAttributeList(list);
        let created = created?;
        drop(OwnedHandle::from_raw_handle(created.hThread));
        Ok((OwnedHandle::from_raw_handle(created.hProcess), job, created.dwProcessId))
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.output.lock().unread = true;
        self.output.room.notify_all();
        self.hang_up();
        // SAFETY: o aviso só mexe no que nunca é liberado, então não é preciso esperar por ele.
        unsafe { UnregisterWaitEx(self.waiter, null_mut()) };
    }
}

impl Read for Program {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut held = self.output.lock();
        if held.bytes.is_empty() {
            return if held.closed { Ok(0) } else { Err(io::ErrorKind::WouldBlock.into()) };
        }
        let n = held.bytes.read(buf)?;
        drop(held);
        self.output.room.notify_all();
        Ok(n)
    }
}

impl Write for Program {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.keys.send(buf.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
