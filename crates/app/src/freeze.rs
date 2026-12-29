//! Diagnostic branch only: when the window draws no frame for a while, write where every thread
//! of the app stands to `rekordcraft-freeze.txt` beside the program (or in the temp folder).
//! Only addresses in the program and system libraries, and steps of the export: no names.
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type Handle = *mut c_void;
const FRAMES: usize = 60;
/// Longer without a frame than this counts as a freeze (idle, the app draws once a second).
const FROZEN_MS: u64 = 6000;

static T0: OnceLock<Instant> = OnceLock::new();
static FRAME: AtomicU64 = AtomicU64::new(0);
static MAIN: AtomicU32 = AtomicU32::new(0);

/// CONTEXT of x86_64: 1232 bytes, 16-aligned; ContextFlags at 0x30, Rsp at 0x98, Rip at 0xF8.
#[repr(C, align(16))]
struct Context([u8; 1232]);

impl Context {
    fn get(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.0[at..at + 8].try_into().unwrap())
    }
    fn set(&mut self, at: usize, v: u64) {
        self.0[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
}

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    thread: u32,
    process: u32,
    pri: i32,
    delta: i32,
    flags: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> Handle;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> Handle;
    fn SuspendThread(h: Handle) -> u32;
    fn ResumeThread(h: Handle) -> u32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetThreadContext(h: Handle, c: *mut Context) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> Handle;
    fn Thread32First(h: Handle, e: *mut ThreadEntry) -> i32;
    fn Thread32Next(h: Handle, e: *mut ThreadEntry) -> i32;
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut c_void) -> *mut c_void;
    fn RtlVirtualUnwind(kind: u32, base: u64, pc: u64, entry: *mut c_void, c: *mut Context, data: *mut *mut c_void, frame: *mut u64, ptrs: *mut c_void) -> *mut c_void;
    fn ReadProcessMemory(p: Handle, at: *const c_void, to: *mut c_void, n: usize, got: *mut usize) -> i32;
    fn GetModuleHandleExW(flags: u32, at: *const c_void, h: *mut Handle) -> i32;
    fn GetModuleFileNameW(h: Handle, name: *mut u16, n: u32) -> u32;
}

fn ms() -> u64 {
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn note(s: &str) {
    let name = "rekordcraft-freeze.txt";
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(name)));
    let open = |p: std::path::PathBuf| std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
    if let Some(mut f) = beside.and_then(open).or_else(|| open(std::env::temp_dir().join(name))) {
        let _ = writeln!(f, "{:8} {s}", ms());
    }
}

/// Every frame, on the window's thread.
pub fn frame() {
    FRAME.store(ms(), Relaxed);
    if MAIN.swap(unsafe { GetCurrentThreadId() }, Relaxed) != 0 {
        return;
    }
    note(&format!("=== started, version {}", env!("CARGO_PKG_VERSION")));
    std::thread::spawn(|| {
        let mut reports = 0;
        let mut told = 0;
        while reports < 12 {
            std::thread::sleep(Duration::from_secs(1));
            let at = FRAME.load(Relaxed);
            let age = ms().saturating_sub(at);
            if age < FROZEN_MS {
                if told > 0 {
                    note("frames again");
                    told = 0;
                }
                continue;
            }
            // Twice per freeze, 10 s apart: the same place, or moving on.
            if told == 0 || (told == 1 && age > FROZEN_MS + 10_000) {
                told += 1;
                reports += 1;
                note(&format!("--- no frame for {age} ms"));
                threads();
                note("--- end");
            }
        }
    });
}

fn threads() {
    let me = unsafe { GetCurrentThreadId() };
    let snap = unsafe { CreateToolhelp32Snapshot(4, 0) };
    let mut e = ThreadEntry { size: std::mem::size_of::<ThreadEntry>() as u32, usage: 0, thread: 0, process: 0, pri: 0, delta: 0, flags: 0 };
    let mut ids = Vec::new();
    let mut more = unsafe { Thread32First(snap, &mut e) };
    while more != 0 {
        if e.process == unsafe { GetCurrentProcessId() } && e.thread != me {
            ids.push(e.thread);
        }
        more = unsafe { Thread32Next(snap, &mut e) };
    }
    unsafe { CloseHandle(snap) };
    let main = MAIN.load(Relaxed);
    ids.sort_by_key(|i| *i != main);
    for id in ids {
        let (pcs, n) = stack(id);
        let text: Vec<String> = pcs[..n].iter().map(|pc| place(*pc)).collect();
        note(&format!("thread {id}{}: {}", if id == main { " WINDOW" } else { "" }, text.join(" < ")));
    }
}

/// The thread's return addresses. Nothing is allocated while it is suspended: it may hold the
/// allocator's lock.
fn stack(id: u32) -> ([u64; FRAMES], usize) {
    let mut pcs = [0u64; FRAMES];
    let mut n = 0;
    let mut c = Box::new(Context([0; 1232]));
    // CONTEXT_FULL
    c.0[0x30..0x34].copy_from_slice(&0x0010_000Bu32.to_le_bytes());
    unsafe {
        // Suspend, get context, query.
        let h = OpenThread(0x2 | 0x8 | 0x40, 0, id);
        if h.is_null() {
            return (pcs, 0);
        }
        if SuspendThread(h) != u32::MAX {
            if GetThreadContext(h, &mut *c) != 0 {
                while n < FRAMES && c.get(0xF8) != 0 {
                    let pc = c.get(0xF8);
                    pcs[n] = pc;
                    n += 1;
                    let mut base = 0u64;
                    let f = RtlLookupFunctionEntry(pc, &mut base, std::ptr::null_mut());
                    if f.is_null() {
                        // A leaf: its return address is on top of the stack.
                        let (sp, mut back, mut got) = (c.get(0x98), 0u64, 0usize);
                        if ReadProcessMemory(GetCurrentProcess(), sp as *const c_void, (&raw mut back).cast(), 8, &mut got) == 0 {
                            break;
                        }
                        c.set(0xF8, back);
                        c.set(0x98, sp + 8);
                    } else {
                        let (mut data, mut frame) = (std::ptr::null_mut(), 0u64);
                        RtlVirtualUnwind(0, base, pc, f, &mut *c, &mut data, &mut frame, std::ptr::null_mut());
                    }
                }
            }
            ResumeThread(h);
        }
        CloseHandle(h);
    }
    (pcs, n)
}

/// `module+offset`.
fn place(pc: u64) -> String {
    let mut h: Handle = std::ptr::null_mut();
    // FROM_ADDRESS | UNCHANGED_REFCOUNT
    if unsafe { GetModuleHandleExW(6, pc as *const c_void, &mut h) } == 0 {
        return format!("{pc:#x}");
    }
    let mut name = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(h, name.as_mut_ptr(), 512) } as usize;
    let name = String::from_utf16_lossy(&name[..n]);
    format!("{}+{:#x}", name.rsplit('\\').next().unwrap_or(""), pc - h as u64)
}
