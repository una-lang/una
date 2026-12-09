//! A second fixture binary with a test of the same name as one of tests/oracles.rs.

#[test]
#[ignore = "security timing oracle"]
fn secret_oracle() {
    println!("other run 0: ready at 12.5 ms");
    let p = if std::env::var_os("OTHER_FAILS").is_some() { 2.0e-6 } else { 0.5 };
    assert!(p >= 0.001, "timing-channel verdict: other differs: p = {p:.3e}");
}
