//! A measurement build only, never merged: per task, numbered values written to a file under
//! `UNA_P_OUT`, one line per task. Off, and free of side effects, when `UNA_P_OUT` is unset.
#![allow(unsafe_code)]
#![allow(missing_docs)]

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
    marks: String,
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

fn threads() -> String {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/proc/self/task") {
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(entry.path().join("schedstat")).unwrap_or_default();
            let ns = text.split_whitespace().next().unwrap_or("x").to_owned();
            out.push(format!("{id}:{ns}"));
        }
    }
    out.sort();
    out.join(",")
}

/// At point `i`: this thread's id and its counter values, and at points 1 and 9 every thread's
/// time, kept for the next line.
pub fn mark(i: u32) {
    if !on() {
        return;
    }
    STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        if s.fds.is_none() {
            s.fds = Some(open_all());
        }
        let now = read_all(s.fds.as_deref().unwrap_or(&[]));
        let values: Vec<String> = now.iter().map(|v| v[0].to_string()).collect();
        let add = format!(" x{i}={}/{}", tid(), values.join("/"));
        s.marks.push_str(&add);
        if i == 1 {
            let all = threads();
            s.marks.push_str(&format!(" y{i}={all}"));
        }
    });
}

/// At a task's start: the given values, then the heap's, then two fresh blocks.
pub fn begin(values: &[usize]) {
    if !on() {
        return;
    }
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

/// After a reply: one value more, then the line is appended to this process's file.
pub fn flush() {
    let Some(dir) = dir() else {
        return;
    };
    let line = STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        if !s.open {
            return None;
        }
        s.open = false;
        Some(std::mem::take(&mut s.line))
    });
    let Some(line) = line else {
        return;
    };
    mark(9);
    let all = threads();
    let marks = STATE.with(|cell| std::mem::take(&mut cell.borrow_mut().marks));
    let h = huge().map_or("x".to_owned(), |v| v.to_string());
    let path = std::path::Path::new(dir).join(std::process::id().to_string());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line} h0={h}{marks} y9={all}");
    }
}
