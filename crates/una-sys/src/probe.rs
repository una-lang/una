//! A measurement build only, never merged: per task, numbered values written to a file under
//! `UNA_P_OUT`, one line per task. Off, and free of side effects, when `UNA_P_OUT` is unset.
#![allow(unsafe_code)]
#![allow(missing_docs)]

use std::alloc::GlobalAlloc;
use std::cell::RefCell;
use std::io::Write;
use std::sync::OnceLock;

fn dir() -> Option<&'static str> {
    static DIR: OnceLock<Option<String>> = OnceLock::new();
    DIR.get_or_init(|| std::env::var("UNA_P_OUT").ok().filter(|d| !d.is_empty()))
        .as_deref()
}

pub fn on() -> bool {
    dir().is_some()
}

#[derive(Default)]
struct State {
    fds: Option<Vec<i32>>,
    seq: u64,
    line: String,
    start: Vec<[u64; 3]>,
    open: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[cfg(target_os = "linux")]
fn open_all() -> Vec<i32> {
    let raw = std::env::var("UNA_P_R")
        .ok()
        .and_then(|r| u64::from_str_radix(r.trim_start_matches("0x"), 16).ok());
    let mut list: Vec<(u64, u64)> = vec![(0, 0), (0, 1), (3, 0x10000), (3, 0x10002), (3, 0x10003)];
    if let Some(raw) = raw {
        list.push((4, raw));
    }
    list.into_iter()
        .map(|(kind, config)| {
            let mut attr = [0u64; 8];
            attr[0] = kind | (64u64 << 32);
            attr[1] = config;
            attr[4] = 3;
            attr[5] = 0x60;
            // SAFETY: `attr` is a zeroed 64-byte `perf_event_attr` (size field 64), valid for the
            // call; pid 0 and cpu -1 name the calling thread, and no group fd is given.
            let fd = unsafe {
                libc::syscall(
                    libc::SYS_perf_event_open,
                    attr.as_ptr(),
                    0 as libc::pid_t,
                    -1 as libc::c_int,
                    -1 as libc::c_int,
                    8 as libc::c_ulong,
                )
            };
            fd as i32
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn open_all() -> Vec<i32> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn read_all(fds: &[i32]) -> Vec<[u64; 3]> {
    fds.iter()
        .map(|&fd| {
            let mut v = [0u64; 3];
            if fd >= 0 {
                // SAFETY: `v` is 24 writable bytes, and `fd` is a counter this thread opened.
                let n = unsafe { libc::read(fd, v.as_mut_ptr().cast(), 24) };
                if n != 24 {
                    v = [u64::MAX; 3];
                }
            } else {
                v = [u64::MAX; 3];
            }
            v
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn read_all(_: &[i32]) -> Vec<[u64; 3]> {
    Vec::new()
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn heap() -> [usize; 10] {
    // SAFETY: `mallinfo2` takes no argument and returns a plain struct by value.
    #[allow(deprecated)]
    let m = unsafe { libc::mallinfo2() };
    [
        m.arena, m.ordblks, m.smblks, m.hblks, m.hblkhd, m.usmblks, m.fsmblks, m.uordblks,
        m.fordblks, m.keepcost,
    ]
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn heap() -> [usize; 10] {
    [0; 10]
}

#[cfg(target_os = "linux")]
fn tid() -> i64 {
    // SAFETY: `gettid` takes no argument and cannot fail.
    unsafe { libc::syscall(libc::SYS_gettid) }
}

#[cfg(not(target_os = "linux"))]
fn tid() -> i64 {
    0
}

static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LIVE_B: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static LIVE_N: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static LINES: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

thread_local! {
    static PAUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static TALLY: std::cell::Cell<[u64; 4]> = const { std::cell::Cell::new([0; 4]) };
}

/// Called once at the start of the process.
pub fn start() {
    if on() {
        ON.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn tally(slot: usize, bytes: usize) {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if PAUSE.try_with(|p| p.get()).unwrap_or(true) {
        return;
    }
    let _ = TALLY.try_with(|t| {
        let mut v = t.get();
        v[slot] += 1;
        v[slot + 1] += bytes as u64;
        t.set(v);
    });
    let sign: i64 = if slot == 0 { 1 } else { -1 };
    LIVE_B.fetch_add(sign * bytes as i64, std::sync::atomic::Ordering::Relaxed);
    LIVE_N.fetch_add(sign, std::sync::atomic::Ordering::Relaxed);
}

/// The process's allocator, with numbered tallies.
pub struct Counting;

// SAFETY: every method forwards to `System` with the caller's arguments unchanged, so each keeps
// the contract the caller met; the tallies use no allocation.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's `layout` meets `alloc`'s contract.
        let p = unsafe { std::alloc::System.alloc(layout) };
        if !p.is_null() {
            tally(0, layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: as for `alloc`.
        let p = unsafe { std::alloc::System.alloc_zeroed(layout) };
        if !p.is_null() {
            tally(0, layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: the caller passes a block of this allocator, which is `System`'s.
        unsafe { std::alloc::System.dealloc(ptr, layout) };
        tally(2, layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new: usize) -> *mut u8 {
        // SAFETY: the caller passes a block of this allocator with `layout` and a valid size.
        let p = unsafe { std::alloc::System.realloc(ptr, layout, new) };
        if !p.is_null() {
            tally(2, layout.size());
            tally(0, new);
        }
        p
    }
}

#[cfg(target_os = "linux")]
fn clock() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid, writable `timespec`.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[cfg(not(target_os = "linux"))]
fn clock() -> u64 {
    0
}

fn paused<R>(f: impl FnOnce() -> R) -> R {
    let was = PAUSE.try_with(|p| p.replace(true)).unwrap_or(true);
    let r = f();
    let _ = PAUSE.try_with(|p| p.set(was));
    r
}

/// At point `i`: a line of numbers, kept in memory until [`dump`].
pub fn mark(i: u32) {
    if !on() {
        return;
    }
    let ns = clock();
    let t = TALLY.try_with(|t| t.get()).unwrap_or([0; 4]);
    let g = (
        LIVE_B.load(std::sync::atomic::Ordering::Relaxed),
        LIVE_N.load(std::sync::atomic::Ordering::Relaxed),
    );
    paused(|| {
        let now = STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            if s.fds.is_none() {
                s.fds = Some(open_all());
            }
            read_all(s.fds.as_deref().unwrap_or(&[]))
        });
        let values: Vec<String> = now.iter().map(|v| v[0].to_string()).collect();
        let sched = std::fs::read_to_string("/proc/thread-self/schedstat")
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("/");
        let line = format!(
            "x{i} t{} n{ns} c{} f{}/{}/{}/{} g{}/{} s{sched}\n",
            tid(),
            values.join("/"),
            t[0],
            t[1],
            t[2],
            t[3],
            g.0,
            g.1
        );
        if let Ok(mut lines) = LINES.lock() {
            lines.push_str(&line);
        }
    });
}

/// Writes the lines kept so far to this process's file.
pub fn dump() {
    let Some(dir) = dir() else {
        return;
    };
    paused(|| {
        let text = LINES
            .lock()
            .map(|mut l| std::mem::take(&mut *l))
            .unwrap_or_default();
        let h = huge().map_or("x".to_owned(), |v| v.to_string());
        let path = std::path::Path::new(dir).join(std::process::id().to_string());
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = write!(f, "{text}");
            let _ = writeln!(f, "h0={h}");
        }
    });
}

/// At a task's start: the given values, then the heap's, then two fresh blocks.
pub fn begin(values: &[usize]) {
    if !on() {
        return;
    }
    let g = (
        LIVE_B.load(std::sync::atomic::Ordering::Relaxed),
        LIVE_N.load(std::sync::atomic::Ordering::Relaxed),
    );
    paused(|| begin_at(values, g));
}

fn begin_at(values: &[usize], g: (i64, i64)) {
    let h = heap();
    let b0 = Box::new([0u8; 64]);
    let b1 = vec![0u8; 4096];
    let mut line = String::new();
    for (i, v) in values.iter().enumerate() {
        line.push_str(&format!(" a{i}={v:#x}"));
    }
    line.push_str(&format!(
        " a{}={:#x} a{}={:#x}",
        values.len(),
        &*b0 as *const _ as usize,
        values.len() + 1,
        b1.as_ptr() as usize
    ));
    for (i, v) in h.iter().enumerate() {
        line.push_str(&format!(" m{i}={v}"));
    }
    line.push_str(&format!(" g0={} g1={}", g.0, g.1));
    drop(b1);
    drop(b0);
    STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        if s.fds.is_none() {
            s.fds = Some(open_all());
        }
        s.seq += 1;
        s.line = format!("s{} t{}{line}", s.seq, tid());
        s.open = true;
        let start = read_all(s.fds.as_deref().unwrap_or(&[]));
        s.start = start;
    });
}

/// Before a reply: the counters since the last `begin` of this thread.
pub fn end() {
    if !on() {
        return;
    }
    paused(end_at);
}

fn end_at() {
    STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        if !s.open {
            return;
        }
        let now = read_all(s.fds.as_deref().unwrap_or(&[]));
        let mut add = String::new();
        for (i, (a, b)) in s.start.iter().zip(now.iter()).enumerate() {
            if a[0] == u64::MAX || b[0] == u64::MAX {
                add.push_str(&format!(" c{i}=x"));
            } else {
                add.push_str(&format!(
                    " c{i}={}:{}:{}",
                    b[0].wrapping_sub(a[0]),
                    b[1].wrapping_sub(a[1]),
                    b[2].wrapping_sub(a[2])
                ));
            }
        }
        s.line.push_str(&add);
    });
}

fn huge() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = text.lines().find(|l| l.starts_with("AnonHugePages:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// After a reply: point 9, and the task's line kept with the others.
pub fn flush() {
    if !on() {
        return;
    }
    mark(9);
    paused(|| {
        let line = STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            if !s.open {
                return None;
            }
            s.open = false;
            Some(std::mem::take(&mut s.line))
        });
        if let Some(line) = line
            && let Ok(mut lines) = LINES.lock()
        {
            lines.push_str(&line);
            lines.push('\n');
        }
    });
}
