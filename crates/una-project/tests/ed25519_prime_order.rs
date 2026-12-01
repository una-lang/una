//! Ed25519 keys and `R` must be of prime order (ADR 0122 rule 38, amendment of 2026-12-01,
//! #2508): a point of mixed order, neither small nor in the prime-order subgroup, is refused as a
//! key (`Refusal::Key`) or as `R` (`Refusal::R`), so the cofactored and the cofactorless
//! equations agree on every signature accepted. Honest signatures, whatever the sign bits of
//! their key and `R`, still verify.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use curve25519_dalek::constants::EIGHT_TORSION;
use curve25519_dalek::edwards::{CompressedEdwardsY, EdwardsPoint};
use ed25519_dalek::{Signer, SigningKey};
use una_project::tlog::ed25519::{Refusal, verify};

const MESSAGE: &[u8] = b"una #2508: keys and R of prime order";

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn point(encoding: &[u8]) -> EdwardsPoint {
    CompressedEdwardsY(encoding.try_into().unwrap())
        .decompress()
        .unwrap()
}

/// A point of mixed order is decodable, canonical, not of small order and not torsion-free.
fn assert_mixed(encoding: &[u8]) {
    let p = point(encoding);
    assert!(!p.is_small_order());
    assert!(!p.is_torsion_free());
    assert_eq!(p.compress().as_bytes(), encoding);
}

/// Speccheck case 3 of "Taming the many EdDSAs" (Chalkias, Garillot, Nikolaenko, SSR 2020),
/// `cases.json` of https://github.com/novifinancial/ed25519-speccheck at
/// 65519336fda78a3d016e947df6d82848aca0c9da: `A` and `R` of mixed order, and the cofactorless
/// equation holds. Rule 38 as amended refuses it for its key.
const CASE_3: (&str, &str, &str) = (
    "9bd9f44f4dcc75bd531b56b2cd280b0bb38fc1cd6d1230e14861d861de092e79",
    "cdb267ce40c5cd45306fa5d2f29731459387dbf9eb933b7bd5aed9a765b88d4d",
    "9046a64750444938de19f227bb80485e92b83fdb4b6506c160484c016cc1852f87909e14428a7a1d62e9f22f3d3ad7802db02eb2e688b6c52fcd6648a98bd009",
);

#[test]
fn speccheck_case_3_is_refused_for_its_key() {
    let (message, key, signature) = (hex(CASE_3.0), hex(CASE_3.1), hex(CASE_3.2));
    assert_mixed(&key);
    assert_mixed(&signature[..32]);
    // The cofactorless equation alone accepts it: the refusal is the order test's.
    let library = ed25519_dalek::VerifyingKey::from_bytes(&key.clone().try_into().unwrap())
        .unwrap()
        .verify_strict(
            &message,
            &ed25519_dalek::Signature::from_bytes(&signature.clone().try_into().unwrap()),
        );
    assert!(library.is_ok());
    assert_eq!(verify(&key, &message, &signature), Err(Refusal::Key));
}

/// A key with a torsion component added, under a signature that is otherwise well formed.
#[test]
fn a_mixed_order_key_is_refused_as_key() {
    let signing = SigningKey::from_bytes(&[7; 32]);
    let signature = signing.sign(MESSAGE).to_bytes();
    let honest = signing.verifying_key().to_edwards();
    for torsion in &EIGHT_TORSION[1..] {
        let key = (honest + torsion).compress().to_bytes();
        assert_mixed(&key);
        assert_eq!(verify(&key, MESSAGE, &signature), Err(Refusal::Key));
    }
}

/// An honest signature whose `R` has a torsion component added: refused as `R`, before the
/// equation.
#[test]
fn a_mixed_order_r_is_refused_as_r() {
    let signing = SigningKey::from_bytes(&[11; 32]);
    let key = signing.verifying_key().to_bytes();
    let signature = signing.sign(MESSAGE).to_bytes();
    let r = point(&signature[..32]);
    for torsion in &EIGHT_TORSION[1..] {
        let mut forged = signature;
        let mixed = (r + torsion).compress().to_bytes();
        assert_mixed(&mixed);
        forged[..32].copy_from_slice(&mixed);
        assert_eq!(verify(&key, MESSAGE, &forged), Err(Refusal::R));
    }
}

/// The order test comes after the encoding tests and keeps the order of refusals: a mixed key
/// with a mixed `R` and an `S` above the order is refused for its key; a good key with a mixed
/// `R` and an `S` above the order, for `R`.
#[test]
fn the_order_of_refusals_is_kept() {
    let (message, key, signature) = (hex(CASE_3.0), hex(CASE_3.1), hex(CASE_3.2));
    let mut bad_s = signature.clone();
    bad_s[32..].copy_from_slice(&[0xff; 32]);
    assert_eq!(verify(&key, &message, &bad_s), Err(Refusal::Key));
    let signing = SigningKey::from_bytes(&[13; 32]);
    let good_key = signing.verifying_key().to_bytes();
    assert_eq!(verify(&good_key, &message, &bad_s), Err(Refusal::R));
}

/// Honest signatures still verify, with every combination of the sign bits (bit 255) of the
/// key and of `R`: the order test reads the point, not only its `y`. Every seed from 0 to 255
/// is checked; the first seed of each of the four sign-bit kinds is found by that search and
/// compared to its fixed value, so a change to the signer or to the message shows.
#[test]
fn honest_signatures_still_verify_whatever_the_sign_bits() {
    let mut found = [None::<u8>; 4];
    for seed in 0..=u8::MAX {
        let signing = SigningKey::from_bytes(&[seed; 32]);
        let key = signing.verifying_key().to_bytes();
        let signature = signing.sign(MESSAGE).to_bytes();
        assert_eq!(verify(&key, MESSAGE, &signature), Ok(()), "seed {seed}");
        let kind = usize::from(key[31] >> 7) * 2 + usize::from(signature[31] >> 7);
        found[kind].get_or_insert(seed);
    }
    // The first seed of each kind, pinned: indexed by (key sign bit) * 2 + (R sign bit). A
    // change to the signer, the message or the search shows here (#2514).
    assert_eq!(found, [Some(1), Some(0), Some(2), Some(16)]);
    // Both sign bits set: the vector that L1 of the review of #2507 asks for.
    let seed = found[3].unwrap();
    let signing = SigningKey::from_bytes(&[seed; 32]);
    let key = signing.verifying_key().to_bytes();
    let signature = signing.sign(MESSAGE).to_bytes();
    assert_eq!(key[31] & 0x80, 0x80);
    assert_eq!(signature[31] & 0x80, 0x80);
    assert!(point(&key).is_torsion_free());
    assert!(point(&signature[..32]).is_torsion_free());
    assert_eq!(verify(&key, MESSAGE, &signature), Ok(()));
}

/// RFC 8032 §7.1, TEST 1: still accepted.
#[test]
fn rfc_8032_test_1_still_verifies() {
    let key = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let signature = hex(concat!(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
        "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    ));
    assert_eq!(verify(&key, b"", &signature), Ok(()));
}
