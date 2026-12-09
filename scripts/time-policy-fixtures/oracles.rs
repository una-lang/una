//! Fixture oracles for scripts/time-policy-test.py: each fails when its variable is set.

fn fails(variable: &str) -> bool {
    std::env::var_os(variable).is_some()
}

#[test]
#[ignore = "security timing oracle"]
fn printing_oracle() {
    for run in 0..3 {
        println!("native run {run} key 0: ready at 630.7 ms, probe 18.65 ms");
    }
    let p = if fails("PRINTING_FAILS") { 3.1e-4 } else { 6.803e-1 };
    eprintln!("key 0 against key 1: U = 112, z = 0.412, p = {p:.3e}");
    assert!(p >= 0.001, "timing-channel verdict: key 0 and key 1 differ: p = {p:.3e}");
}

#[test]
#[ignore = "security timing oracle"]
fn quiet_oracle() {}

#[test]
#[ignore = "security timing oracle"]
fn secret_oracle() {
    let started = std::time::Instant::now();
    println!("native run 0 key 0: ready at 630.7 ms, probe {:?}", started.elapsed() * 0);
    let p = if fails("SECRET_FAILS") { 1.2e-5 } else { 0.41 };
    assert!(p >= 0.001, "timing-channel verdict: key 0 and key 1 differ: p = {p:.3e}");
}

#[test]
#[ignore = "security timing oracle"]
fn functional_oracle() {
    println!("native run 0 key 0: building");
    let code = if fails("FUNCTIONAL_FAILS") { Some(1) } else { Some(0) };
    assert_eq!(code, Some(0), "`una build` of the oracle program failed");
}

#[test]
#[ignore = "security timing oracle"]
fn helper_panic_oracle() {
    let _ = std::thread::spawn(|| panic!("timing-channel verdict: a helper thread said so")).join();
    println!("after the helper");
    assert!(!fails("HELPER_FAILS"), "the server answered 500");
}

#[test]
#[ignore = "security timing oracle"]
fn guarded_oracle() {
    let p = if fails("GUARDED_FAILS") { 1.2e-5 } else { 0.41 };
    assert!(p >= 0.001, "timing-channel verdict: the guard p = {p:.3e}");
}
