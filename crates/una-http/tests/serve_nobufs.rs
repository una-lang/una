//! A write the kernel refuses for want of buffer space (`ENOBUFS`, #2496): transient, so the
//! connection waits (1 ms doubling to a cap) and tries again within the deadline it already
//! has; the reply is then written whole. A refusal that lasts past the `write` timer still cuts
//! the connection at that timer, and any other write error still cuts it at once. The serve
//! engine is the same code in both engines (ADR 0123 rules 20 and 21), so these runs over
//! scripted sockets hold for the interpreter and for native code alike.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use una_http::reply::Reply;
use una_http::serve::sim::{Reads, Sim};
use una_http::serve::thread::{BACKOFF_CAP_NANOS, BACKOFF_FIRST_NANOS};

const GRANT: &str = "serve:http://127.0.0.1:8080;write=1;peer=none";
const MS: u64 = 1_000_000;

fn get(path: &str) -> Vec<u8> {
    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").into_bytes()
}

fn reply(body: &str) -> Reply {
    Reply {
        status: 200,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

/// A connection whose request was delivered and answered with `body`, its first `refusals`
/// writes failing with `errno`.
fn answered(refusals: u64, errno: i32, body: &str) -> Sim {
    let mut sim = Sim::new(&[GRANT], 1);
    assert!(sim.connect(1, 0, "192.0.2.1:10001", Reads::Eager));
    sim.fail_writes(1, refusals, errno);
    sim.send(1, &get("/big"));
    let mut exchange = sim.deliver().unwrap();
    exchange.reply(&reply(body)).unwrap();
    sim.flush();
    sim
}

#[test]
fn a_write_refused_for_buffer_space_is_tried_again_and_the_reply_is_whole() {
    let body = "x".repeat(100_000);
    let mut sim = answered(5, libc::ENOBUFS, &body);
    // Refused at 0, then tried at 1, 3, 7 and 15 ms, each refused, the waits doubling.
    assert!(sim.received(1).is_empty());
    assert!(!sim.closed(1));
    // The connection's `write` timer and at most one wake: never more.
    assert!(sim.timers() <= 2, "{} timers", sim.timers());
    sim.run_to_ms(30);
    assert!(sim.received(1).is_empty());
    assert!(!sim.closed(1));
    sim.run_to_ms(31);
    let wire = sim.wire(1).unwrap();
    assert_eq!(wire.out.first().map(|(at, _)| *at), Some(31 * MS));
    let text = String::from_utf8(sim.received(1)).unwrap();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(text.ends_with(&body));
    // Kept open for the next request, and the wake is gone: the `idle` timer only.
    assert!(!sim.closed(1));
    assert_eq!(sim.timers(), 1);
    // The next request is answered at once: the waits start again from the first.
    sim.send(1, &get("/again"));
    let mut exchange = sim.deliver().unwrap();
    exchange.reply(&reply("again")).unwrap();
    sim.flush();
    assert!(
        String::from_utf8(sim.received(1))
            .unwrap()
            .ends_with("again")
    );
}

#[test]
fn the_waits_double_up_to_the_cap() {
    assert_eq!(BACKOFF_FIRST_NANOS, MS);
    let mut sim = answered(12, libc::ENOBUFS, "capped");
    // 1, 2, 4, 8, 16, 32 ms, then 32 ms each: tries at 0, 1, 3, 7, 15, 31, 63, 95, ...,
    // the thirteenth at 31 + 7 * 32 = 255 ms.
    let cap = BACKOFF_CAP_NANOS / MS;
    assert_eq!(cap, 32);
    let last = 31 + 7 * cap;
    sim.run_to_ms(last - 1);
    assert!(sim.received(1).is_empty());
    sim.run_to_ms(last);
    let wire = sim.wire(1).unwrap();
    assert_eq!(wire.out.first().map(|(at, _)| *at), Some(last * MS));
    assert!(sim.received(1).ends_with(b"capped"));
}

#[test]
fn a_refusal_past_the_write_timer_cuts_the_connection_at_that_timer() {
    let mut sim = answered(u64::MAX, libc::ENOBUFS, "never");
    sim.run_to_ms(999);
    assert!(!sim.closed(1));
    assert!(sim.timers() <= 2, "{} timers", sim.timers());
    // `write=1`: cut at one second from the reply, as without the retries.
    sim.run_to_ms(1_001);
    assert!(sim.closed(1));
    assert_eq!(sim.wire(1).unwrap().closed_at, Some(1_000 * MS));
    assert!(sim.received(1).is_empty());
    // Nothing left armed: neither the timer nor the wake.
    assert_eq!(sim.timers(), 0);
    assert_eq!(sim.open(), 0);
}

#[test]
fn any_other_write_error_still_cuts_at_once() {
    let sim = answered(1, libc::ECONNRESET, "reset");
    assert!(sim.closed(1));
    assert_eq!(sim.wire(1).unwrap().closed_at, Some(0));
    assert!(sim.received(1).is_empty());
    assert_eq!(sim.timers(), 0);
}

#[test]
fn a_host_answer_refused_for_buffer_space_is_tried_again() {
    let mut sim = Sim::new(&[GRANT], 1);
    assert!(sim.connect(1, 0, "192.0.2.1:10001", Reads::Eager));
    sim.fail_writes(1, 2, libc::ENOBUFS);
    // A request line the reader refuses: the host answers `505` and closes.
    sim.send(1, b"NOT A REQUEST\r\n\r\n");
    assert!(sim.received(1).is_empty());
    sim.run_to_ms(3);
    let text = String::from_utf8(sim.received(1)).unwrap();
    assert!(text.starts_with("HTTP/1.1 505"), "{text}");
    assert_eq!(
        sim.wire(1).unwrap().out.first().map(|(at, _)| *at),
        Some(3 * MS)
    );
}
