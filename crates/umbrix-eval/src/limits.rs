//! How long a program may run and how much memory it may ask for.

use std::alloc::{GlobalAlloc, Layout, System};
use std::process;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

/// Exit codes of a program that went over a limit, as `timeout` and Linux do.
const OUT_OF_TIME: i32 = 124;
const OUT_OF_MEMORY: i32 = 137;

/// Programs started by this one that have not ended, to end them with it.
static CHILDREN: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub(crate) struct Child(u32);

impl Child {
    pub fn note(id: u32) -> Self {
        CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).push(id);
        Self(id)
    }
}

/// The program is ending from another thread.
static STOPPING: AtomicBool = AtomicBool::new(false);

impl Drop for Child {
    fn drop(&mut self) {
        // It ended because of `stop`: going on could end the program first, as if all was well.
        while STOPPING.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(50));
        }
        CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).retain(|id| *id != self.0);
    }
}

#[cfg(unix)]
fn kill(id: u32) {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    if let Ok(pid) = i32::try_from(id) {
        // SAFETY: it only receives numbers, and the pid is of a child not waited for yet.
        unsafe { kill(pid, SIGKILL) };
    }
}

#[cfg(windows)]
fn kill(id: u32) {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const PROCESS_TERMINATE: u32 = 1;
    // SAFETY: the handle is checked before using it, and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, id);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn kill(_: u32) {}

/// Ends everything at once, from any thread and whatever the program is doing.
fn stop(why: &str, code: i32) -> ! {
    STOPPING.store(true, Ordering::SeqCst);
    eprintln!("{}", why);
    if let Ok(children) = CHILDREN.try_lock() {
        children.iter().for_each(|id| kill(*id));
    }
    if let Some(hook) = crate::EXIT_HOOK.get() {
        hook();
    }
    process::exit(code)
}

/// Stops the program if it is still running after that long.
pub fn limit_time(limit: Duration, shown: String) {
    thread::spawn(move || {
        thread::sleep(limit);
        stop(
            &format!("El programa se detuvo: pasó de {}, el límite de --tiempo.", shown),
            OUT_OF_TIME,
        )
    });
}

/// Zero while there is no limit.
static MEMORY: AtomicUsize = AtomicUsize::new(0);
static USED: AtomicUsize = AtomicUsize::new(0);

/// From now on the program may ask for that many bytes more. It counts the memory of its
/// values; not the one of the programs that it starts.
pub fn limit_memory(bytes: usize) {
    // What is in use now will be given back without having been counted: a cushion keeps the
    // count from going below zero.
    USED.store(CUSHION, Ordering::Relaxed);
    MEMORY.store(bytes.saturating_add(CUSHION), Ordering::Relaxed);
}

const CUSHION: usize = usize::MAX / 4;

pub(crate) fn memory_limit() -> Option<usize> {
    match MEMORY.load(Ordering::Relaxed) {
        0 => None,
        limit => Some(limit - CUSHION),
    }
}

/// The allocator of the system, counting only when there is a limit.
pub struct Counted;

impl Counted {
    #[inline]
    fn more(size: usize) {
        let limit = MEMORY.load(Ordering::Relaxed);
        if limit != 0 && USED.fetch_add(size, Ordering::Relaxed) + size > limit {
            Self::too_much();
        }
    }

    #[inline]
    fn less(size: usize) {
        if MEMORY.load(Ordering::Relaxed) != 0 {
            USED.fetch_sub(size, Ordering::Relaxed);
        }
    }

    #[cold]
    fn too_much() {
        // Without the limit, the message and the cleaning have memory to work with.
        let limit = MEMORY.swap(0, Ordering::Relaxed);
        if limit == 0 {
            return;
        }
        let mb = (limit - CUSHION) / (1024 * 1024);
        stop(
            &format!("El programa se detuvo: necesita más de {} MB, el límite de --memoria.", mb),
            OUT_OF_MEMORY,
        )
    }
}

// SAFETY: every call goes to the allocator of the system with the same arguments.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::more(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::more(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        Self::less(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if size > layout.size() {
            Self::more(size - layout.size());
        } else {
            Self::less(layout.size() - size);
        }
        unsafe { System.realloc(ptr, layout, size) }
    }
}
