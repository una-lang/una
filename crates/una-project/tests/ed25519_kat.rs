//! Known answers for Ed25519 (#2472): the key, key-file and signature encodings stay
//! byte-identical across versions of `ed25519-dalek`, so the keys, signed notes and packages made
//! before a version move still parse, sign the same and verify.
//!
//! The fixed key's answers were made with `ed25519-dalek 2.2.0` (on `curve25519-dalek 4.1.3`),
//! the version before the move to 3.0 (RUSTSEC-2026-0620); the other vector is RFC 8032 §7.1,
//! TEST 1. Ed25519 signing is deterministic (RFC 8032 §5.1.6), so a library that encodes the same
//! signs the same bytes.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use ed25519_dalek::Signer as _;
use una_project::registry::keyfile::SigningKey;
use una_project::tlog::ed25519::{Refusal, verify};

/// The bytes of a hexadecimal text.
fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// The fixed secret of the known answers: byte `i` is `7i + 3`.
fn seed() -> [u8; 32] {
    core::array::from_fn(|i| u8::try_from(i).unwrap().wrapping_mul(7).wrapping_add(3))
}

const NAME: &str = "kat.example/one";
const MESSAGE: &[u8] = b"una ed25519 known answer\n";
const PUBLIC: &str = "755c4cb9256ca7cdc4acfdc6cfeeda849017e5b9f9514e99191bd67e0b0d4276";
const SIGNATURE: &str = "60929b9b0520aeda1a633b8d96df7c9a73fbe07dd6a394e70fbd6061af5b0651\
                         bf66553cde390519f610753696b78ee5ea159c842da3627966bac409f553aa07";
const KEY_FILE: &str =
    "ita-keyfile/1\nname kat.example/one\nsecret AwoRGB8mLTQ7QklQV15lbHN6gYiPlp2kq7K5wMfO1dw=\n";
const SIGN_LINE: &str = "\u{2014} kat.example/one 5lmUc2CSm5sFIK7aGmM7jZbffJpz++B91qOU5w+9YGGvWwZRv2ZVPN45BRn2EHU2lreO5eoVnIQto2J5ZrrECfVTqgc=\n";

#[test]
fn the_fixed_key_encodes_and_signs_as_before() {
    let key = SigningKey::from_secret(NAME, &seed()).unwrap();
    assert_eq!(key.key().public.to_vec(), unhex(PUBLIC));
    assert_eq!(key.encode(), KEY_FILE);
    assert_eq!(
        key.sign_line(std::str::from_utf8(MESSAGE).unwrap()),
        SIGN_LINE
    );

    let library = ed25519_dalek::SigningKey::from_bytes(&seed());
    assert_eq!(library.to_bytes(), seed());
    assert_eq!(library.verifying_key().to_bytes().to_vec(), unhex(PUBLIC));
    assert_eq!(library.sign(MESSAGE).to_bytes().to_vec(), unhex(SIGNATURE));
}

#[test]
fn a_key_file_written_before_parses_to_the_same_key() {
    let key = SigningKey::parse(KEY_FILE).unwrap();
    assert_eq!(key.key().name, NAME);
    assert_eq!(key.key().public.to_vec(), unhex(PUBLIC));
    assert_eq!(key.encode(), KEY_FILE);
}

#[test]
fn a_signature_made_before_verifies_and_a_changed_one_does_not() {
    let public = unhex(PUBLIC);
    let signature = unhex(SIGNATURE);
    assert_eq!(verify(&public, MESSAGE, &signature), Ok(()));

    let mut flipped = signature.clone();
    flipped[0] ^= 1;
    assert!(verify(&public, MESSAGE, &flipped).is_err());
    assert_eq!(
        verify(&public, b"una ed25519 known answer?", &signature),
        Err(Refusal::Equation)
    );
    let mut other_key = public.clone();
    other_key[0] ^= 1;
    assert!(verify(&other_key, MESSAGE, &signature).is_err());
}

#[test]
fn rfc_8032_test_1() {
    let secret: [u8; 32] =
        unhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
            .try_into()
            .unwrap();
    let public = unhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let signature = unhex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    );
    let library = ed25519_dalek::SigningKey::from_bytes(&secret);
    assert_eq!(library.verifying_key().to_bytes().to_vec(), public);
    assert_eq!(library.sign(b"").to_bytes().to_vec(), signature);
    assert_eq!(verify(&public, b"", &signature), Ok(()));
}
