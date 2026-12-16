//! The costs of the HTTP wire format (ADR 0123, Costs): writing a reply, reading a request and a
//! chunked body, making a test request and reading a serve script are linear in their bytes.
//! Moved from the unit tests of `src/reply`, `src/request`, `src/strict` and
//! `src/serve/script_file` (#2993, choice (a)): they use only the crate's public API, so their
//! bounds go through the policy of time-based checks of `una-cli/tests/common/timing.rs` (Owner
//! decisions 61 and 67), which a unit test of `src` may not call. Each bound, scale and size is
//! the unit test's own.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::{Duration, Instant};

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_http::reply::{Framing, Reply, write};
use una_http::request::{Request, RequestLimits, RequestReader, Scheme, test_request};
use una_http::serve::script_file;
use una_http::strict::{ChunkedBody, HeadBudget, Method, Refusal};

/// A growth check (Owner decisions 61 and 67) of the bound `large < small * bound + slack`, with
/// `large` measured at `scale` times the size of `small`: the same bound as the ratio
/// `large / (small + slack / bound) < bound`, which [`timing::performance_growth`] judges, so that
/// a miss warns before 1.0.0 and a jump of complexity class still fails.
#[track_caller]
fn growth_within(
    what: &str,
    small: Duration,
    large: Duration,
    scale: f64,
    bound: f64,
    slack: Duration,
    message: impl FnOnce() -> String,
) {
    let growth = large.as_secs_f64() / (small.as_secs_f64() + slack.as_secs_f64() / bound);
    timing::performance_growth(what, growth, scale, bound, || {
        format!("{} (growth past the slack {growth:.1}x)", message())
    });
}

/// One request read from `bytes` fed in pieces at `splits`: the request and the bytes read (the
/// helper of the unit tests of `src/request`).
fn read_split(
    bytes: &[u8],
    splits: &[usize],
    limits: RequestLimits,
    scheme: Scheme,
) -> Result<(Request, usize), Refusal> {
    let mut reader = RequestReader::new(limits, scheme);
    let mut from = 0;
    for &at in splits.iter().chain(std::iter::once(&bytes.len())) {
        let at = at.clamp(from, bytes.len());
        let progress = reader.feed(&bytes[from..at])?;
        if progress.done {
            return Ok((reader.finish()?, from + progress.used));
        }
        assert_eq!(
            progress.used,
            at - from,
            "an unfinished request reads its whole piece"
        );
        from = at;
    }
    // The connection ended before the request did.
    Err(Refusal::BadRequest)
}

/// A chunked body read from `bytes` fed in pieces at `splits`: the body, and the bytes read (the
/// helper of the unit tests of `src/strict`).
fn read_chunked(
    bytes: &[u8],
    splits: &[usize],
    max_body: u64,
    trailers: HeadBudget,
) -> Result<(Vec<u8>, usize), Refusal> {
    let mut chunked = ChunkedBody::new(max_body, trailers);
    let mut body = Vec::new();
    let mut from = 0;
    for &at in splits.iter().chain(std::iter::once(&bytes.len())) {
        let at = at.clamp(from, bytes.len());
        let used = chunked.feed(&bytes[from..at], &mut body)?;
        if chunked.done() {
            assert_eq!(chunked.length(), u64::try_from(body.len()).unwrap());
            return Ok((body, from + used));
        }
        assert_eq!(used, at - from, "an unfinished body reads its whole piece");
        from = at;
    }
    // The connection ended before the body did.
    Err(Refusal::BadRequest)
}

const ROOMY: HeadBudget = HeadBudget {
    lines: 100,
    bytes: 16 * 1024,
};

#[test]
fn writing_is_linear() {
    let open = Framing {
        head: false,
        close: false,
        date: 784_111_777,
    };
    let time = |n: usize| {
        let given = Reply {
            status: 200,
            headers: vec![("x".to_owned(), "y".to_owned())],
            body: "z".repeat(n),
        };
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let mut out = Vec::new();
            write(&given, open, &mut out).unwrap();
            assert!(out.len() > n);
            best = best.min(start.elapsed());
        }
        best
    };
    let small = time(1 << 16);
    let large = time(1 << 20);
    growth_within(
        "reply writing",
        small,
        large,
        16.0,
        128.0,
        Duration::from_millis(5),
        || format!("16x the body took {large:?} against {small:?}"),
    );
}

#[test]
fn reading_is_linear() {
    // Headers from 1 to 1000 lines, and bodies of one-byte chunks: the time per byte does not
    // grow with the size. A quadratic step multiplies the time by 16 more than the bytes do.
    let limits = RequestLimits {
        line: 1 << 20,
        headers: 1 << 20,
        header: 1 << 26,
        body: 1 << 26,
    };
    let best = |bytes: &[u8]| {
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            assert!(read_split(bytes, &[], limits, Scheme::Http).is_ok());
            best = best.min(start.elapsed());
        }
        best
    };
    let headers = |n: usize| {
        let mut bytes = b"GET / HTTP/1.1\r\nHost: h\r\n".to_vec();
        for i in 0..n {
            bytes.extend_from_slice(format!("X-{i}: value {i}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\r\n");
        bytes
    };
    let chunks = |n: usize| {
        let mut bytes =
            b"POST / HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        bytes.extend_from_slice(&b"1\r\nx\r\n".repeat(n));
        bytes.extend_from_slice(b"0\r\n\r\n");
        bytes
    };
    for make in [&headers as &dyn Fn(usize) -> Vec<u8>, &chunks] {
        let small = best(&make(1 << 12));
        let large = best(&make(1 << 16));
        growth_within(
            "request reading",
            small,
            large,
            16.0,
            128.0,
            Duration::ZERO,
            || format!("16x the bytes took {large:?} against {small:?}"),
        );
    }
    // One request split at every byte boundary: each split costs the same. A duration budget
    // (Owner decision 61): 64 times the whole request read at once, and 50 ms.
    let bytes = headers(1000);
    let start = Instant::now();
    let mut reader = RequestReader::new(limits, Scheme::Http);
    for byte in bytes.chunks(1) {
        reader.feed(byte).unwrap();
    }
    assert!(reader.finish().is_ok());
    let split = start.elapsed();
    let whole = best(&bytes);
    let budget = whole * 64 + Duration::from_millis(50);
    timing::performance(
        "request read byte by byte",
        split.as_secs_f64(),
        budget.as_secs_f64(),
        || format!("read byte by byte in {split:?}, at once in {whole:?}: a budget of {budget:?}"),
    );
}

#[test]
fn a_test_request_is_linear_in_its_target_and_body() {
    let time = |n: usize| {
        let target = format!("/{}", "a/".repeat(n));
        let body = "b".repeat(n * 8);
        let start = Instant::now();
        for _ in 0..4 {
            std::hint::black_box(test_request(Method::Post, &target, &body).unwrap());
        }
        start.elapsed()
    };
    let small = time(2_000);
    let large = time(20_000);
    growth_within(
        "test request",
        small,
        large,
        10.0,
        40.0,
        Duration::from_millis(50),
        || format!("{small:?} {large:?}"),
    );
}

#[test]
fn reading_is_linear_in_the_script() {
    let listeners = vec!["127.0.0.1:8080".to_owned(), "[::1]:8443".to_owned()];
    let script = |n: u64| {
        let mut text = String::new();
        for k in 0..n {
            text.push_str(&format!(
                "{{\"at\": {k}, \"connection\": {k}, \"grant\": \"127.0.0.1:8080\", \"peer\": \"192.0.2.1\", \"reads\": \"eager\"}}\n{{\"at\": {k}, \"connection\": {k}, \"bytes\": \"QUJD\"}}\n"
            ));
        }
        text
    };
    let time = |text: &str| {
        let start = Instant::now();
        assert!(script_file::parse(text, &listeners).is_ok());
        start.elapsed()
    };
    let (small, large) = (script(2_000), script(20_000));
    let a = time(&small);
    let b = time(&large);
    growth_within(
        "serve script reading",
        a,
        b,
        10.0,
        40.0,
        Duration::from_millis(50),
        || format!("{a:?} {b:?}"),
    );
}

#[test]
fn chunked_reading_is_linear() {
    // One-byte chunks, the most framing per byte of body: the time per byte does not grow
    // with the body. A quadratic step would multiply the time by 16 more than the bytes do.
    let time = |n: usize| {
        let mut bytes = b"1\r\nx\r\n".repeat(n);
        bytes.extend_from_slice(b"0\r\n\r\n");
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            let (body, _) = read_chunked(&bytes, &[], u64::MAX, ROOMY).unwrap();
            assert_eq!(body.len(), n);
            best = best.min(start.elapsed());
        }
        best
    };
    let small = time(1 << 14);
    let large = time(1 << 18);
    growth_within(
        "chunked reading",
        small,
        large,
        16.0,
        128.0,
        Duration::ZERO,
        || format!("16x the bytes took {large:?} against {small:?}"),
    );
}
