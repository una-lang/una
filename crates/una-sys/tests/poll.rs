//! The reactor's `kqueue` or `epoll` instance (ADR 0117 slice S7, `docs/plan/0117-s7-design.md`
//! §2): one-shot registrations that report their tokens, deletion, timeouts, and a descriptor
//! that is close-on-exec.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_sys::poll::{Events, Interest, Poller};

fn tokens(poller: &Poller, events: &mut Events, timeout: Duration) -> Vec<u64> {
    poller.wait(events, Some(timeout)).unwrap();
    let mut seen: Vec<u64> = events.tokens().collect();
    seen.sort_unstable();
    seen
}

#[test]
fn a_registration_reports_its_token_once() {
    let poller = Poller::new().unwrap();
    let mut events = Events::with_capacity(8);
    let (mut a, mut b) = UnixStream::pair().unwrap();
    // Nothing to read: the wait times out with no event.
    poller.add(b.as_fd(), Interest::Read, 7).unwrap();
    let start = Instant::now();
    assert!(tokens(&poller, &mut events, Duration::from_millis(30)).is_empty());
    assert!(start.elapsed() >= Duration::from_millis(25));
    // A byte makes it readable: one event with its token, a large one included.
    a.write_all(b"x").unwrap();
    assert_eq!(tokens(&poller, &mut events, Duration::from_secs(5)), [7]);
    // One-shot: the socket stays readable, and no second event comes.
    assert!(tokens(&poller, &mut events, Duration::from_millis(20)).is_empty());
    // Deleting a registration that fired is not an error, nor is deleting it twice.
    poller.delete(b.as_fd(), Interest::Read).unwrap();
    poller.delete(b.as_fd(), Interest::Read).unwrap();
    // A writable socket, with a token above 32 bits.
    poller
        .add(a.as_fd(), Interest::Write, u64::MAX - 1)
        .unwrap();
    assert_eq!(
        tokens(&poller, &mut events, Duration::from_secs(5)),
        [u64::MAX - 1]
    );
    // On `epoll` a registration that fired stays until it is deleted, as the reactor does.
    poller.delete(a.as_fd(), Interest::Write).unwrap();
    // A deleted registration reports nothing, though the socket is ready.
    poller.add(b.as_fd(), Interest::Read, 9).unwrap();
    poller.delete(b.as_fd(), Interest::Read).unwrap();
    assert!(tokens(&poller, &mut events, Duration::from_millis(20)).is_empty());
    // Read and write on two sockets at once.
    poller.add(b.as_fd(), Interest::Read, 1).unwrap();
    poller.add(a.as_fd(), Interest::Write, 2).unwrap();
    let mut seen = Vec::new();
    let start = Instant::now();
    while seen.len() < 2 && start.elapsed() < Duration::from_secs(5) {
        seen.extend(tokens(&poller, &mut events, Duration::from_secs(1)));
    }
    seen.sort_unstable();
    assert_eq!(seen, [1, 2]);
    let mut byte = [0u8];
    b.read_exact(&mut byte).unwrap();
}

#[test]
fn a_peer_that_closes_is_an_event_too() {
    let poller = Poller::new().unwrap();
    let mut events = Events::with_capacity(1);
    let (a, b) = UnixStream::pair().unwrap();
    poller.add(b.as_fd(), Interest::Read, 3).unwrap();
    drop(a);
    assert_eq!(tokens(&poller, &mut events, Duration::from_secs(5)), [3]);
}

/// The descriptor flags of `fd`.
#[allow(unsafe_code)]
fn descriptor_flags(fd: std::os::fd::BorrowedFd<'_>) -> libc::c_int {
    // SAFETY: `F_GETFD` reads the flags of an open descriptor; no memory is touched.
    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) }
}

#[test]
fn the_instance_is_close_on_exec() {
    let poller = Poller::new().unwrap();
    let flags = descriptor_flags(poller.as_fd());
    assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0, "{flags}");
}

#[test]
fn registrations_cost_the_same_at_every_count() {
    // Each add and delete is one system call of O(1) work: ten times the registrations takes
    // about ten times the time, never a hundred. One socket is registered again and again, so
    // the test needs two descriptors, within the default limit of any system.
    let poller = Poller::new().unwrap();
    let (_a, b) = UnixStream::pair().unwrap();
    let mut times = Vec::new();
    for count in [1_000u64, 10_000] {
        let start = Instant::now();
        for token in 0..count {
            poller.add(b.as_fd(), Interest::Read, token).unwrap();
            poller.delete(b.as_fd(), Interest::Read).unwrap();
        }
        times.push(start.elapsed().as_secs_f64());
    }
    let (small, large) = (
        times.first().copied().unwrap(),
        times.last().copied().unwrap(),
    );
    // A growth check (Owner decisions 61 and 67, #2993): `large < small * 40 + 0.05` is the
    // ratio `large / (small + 0.05 / 40)` within 40, at ten times the count.
    let growth = large / (small + 0.05 / 40.0);
    timing::performance_growth("poll registrations", growth, 10.0, 40.0, || {
        format!("{small} then {large}")
    });
}

#[test]
fn a_wait_with_a_huge_timeout_still_returns_the_ready_events() {
    // #1726 review 2, M3: XNU's `kevent` refused a timeout above `INT32_MAX` seconds with
    // `EINVAL`, even with an event ready, so a reactor whose next timer was far away failed
    // every wait. The timeout is cut to what the system takes, on both platforms.
    let poller = Poller::new().unwrap();
    let (mut a, b) = UnixStream::pair().unwrap();
    a.write_all(b"x").unwrap();
    let mut events = Events::with_capacity(4);
    for timeout in [
        Duration::MAX,
        Duration::from_secs(1 << 31),
        Duration::from_secs(u64::from(u32::MAX)),
        Duration::from_secs(1),
    ] {
        poller.add(b.as_fd(), Interest::Read, 7).unwrap();
        assert_eq!(
            poller.wait(&mut events, Some(timeout)).unwrap(),
            1,
            "{timeout:?}"
        );
        assert_eq!(events.tokens().collect::<Vec<_>>(), [7], "{timeout:?}");
        // The registration fired. `kqueue` drops a fired one-shot registration, while `epoll`
        // keeps it, disabled, until it is deleted, and refuses a second add of the same
        // descriptor with `EEXIST` (#1920): the next round re-arms it as the reactors do
        // (`Poller::add`), a delete and then an add, the same on both platforms.
        poller.delete(b.as_fd(), Interest::Read).unwrap();
    }
}

#[test]
fn a_fired_registration_is_re_armed_by_a_delete_then_an_add_on_both_platforms() {
    // #1920: the contract of `Poller::add` on `kqueue` and `epoll` alike. A fired one-shot
    // registration reports nothing more until it is re-armed, and a delete then an add re-arms
    // it, however many times.
    let poller = Poller::new().unwrap();
    let (mut a, b) = UnixStream::pair().unwrap();
    a.write_all(b"x").unwrap();
    let mut events = Events::with_capacity(4);
    for round in 0..3 {
        poller.add(b.as_fd(), Interest::Read, 5).unwrap();
        assert_eq!(
            tokens(&poller, &mut events, Duration::from_secs(5)),
            [5],
            "{round}"
        );
        // One-shot: still readable, but reported once.
        assert_eq!(
            tokens(&poller, &mut events, Duration::from_millis(50)),
            Vec::<u64>::new(),
            "{round}"
        );
        poller.delete(b.as_fd(), Interest::Read).unwrap();
    }
}
