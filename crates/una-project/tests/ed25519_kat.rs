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

// The strict rule (ADR 0122 rule 38 and its amendment of 2026-12-01, #2477, #2508): signatures
// whose cofactorless equation holds, or that a library's decompression takes, but that break a
// strict check. Keys and `R` must be canonical and of prime order (neither small nor mixed);
// the mixed-order cases of the order test itself are in `ed25519_prime_order.rs`. Each
// assertion names the `Refusal` it expects, so a library or code change that loosens one check
// fails here.

/// The group order L, little-endian; a copy of `ORDER` in `src/tlog/ed25519.rs:13` (private).
const ORDER: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

/// The field's prime p = 2^255 - 19, little-endian; a copy of `PRIME` in the module.
const PRIME: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

/// The `y` of the points of small order, sign bit clear, as hex; a copy of `SMALL_ORDER_Y` in
/// the module: 0 (order 4), 1 (the identity), the two of order 8, and p - 1 (order 2).
const SMALL_ORDER_Y: [&str; 5] = [
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000000",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
];

/// The `y` below 19 for which `y + p`, which still fits in 255 bits, is a non-canonical
/// encoding of a point: computed offline by Euler's criterion on (y^2 - 1) / (d y^2 + 1).
/// 0 and 1 are of small order; the others are not (`y` 2, 7, 8, 11, 12, 13 and 17 have no
/// point). The library's decompression reduces `y` modulo p, so it takes every one of them.
const NON_CANONICAL_Y_SMALL: [u8; 2] = [0, 1];
const NON_CANONICAL_Y_LARGE: [u8; 10] = [3, 4, 5, 6, 9, 10, 14, 15, 16, 18];

/// The little-endian sum of `a` and `b`, modulo 2^256.
fn le_add(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let mut sum = [0u8; 32];
    let mut carry = 0u16;
    for (i, out) in sum.iter_mut().enumerate() {
        let total = u16::from(a[i]) + u16::from(b[i]) + carry;
        *out = (total & 0xff) as u8;
        carry = total >> 8;
    }
    sum
}

/// 32 bytes from hex.
fn bytes32(text: &str) -> [u8; 32] {
    unhex(text).try_into().unwrap()
}

/// `encoding` with the sign bit of `x` set.
fn negative(mut encoding: [u8; 32]) -> [u8; 32] {
    encoding[31] |= 0x80;
    encoding
}

/// The non-canonical encoding `y + p` of a `y` below 19, with the given sign bit.
fn above_prime(y: u8, sign: bool) -> [u8; 32] {
    let mut small = [0u8; 32];
    small[0] = y;
    let encoding = le_add(&small, &PRIME);
    if sign { negative(encoding) } else { encoding }
}

/// The 64-byte signature `R || S`.
fn signature(r: &[u8; 32], s: &[u8; 32]) -> Vec<u8> {
    [r.as_slice(), s.as_slice()].concat()
}

/// The `R` and `S` halves of the fixed key's signature.
fn kat_halves() -> ([u8; 32], [u8; 32]) {
    let whole = unhex(SIGNATURE);
    (
        whole[..32].try_into().unwrap(),
        whole[32..].try_into().unwrap(),
    )
}

/// Whether the library's cofactorless, non-strict `verify` takes the signature: the equation
/// holds (and `S` is canonical), with no check of small order or of canonical `A`.
fn equation_holds(key: &[u8; 32], message: &[u8], signature: &[u8]) -> bool {
    use ed25519_dalek::Verifier as _;
    let Ok(key) = ed25519_dalek::VerifyingKey::from_bytes(key) else {
        return false;
    };
    let signature = ed25519_dalek::Signature::from_slice(signature).unwrap();
    key.verify(message, &signature).is_ok()
}

/// Every encoding of a point of small order: the eight canonical ones and the six
/// non-canonical ones (`y` = 1 and p - 1 with the sign bit set, `y` + p for `y` = 0 and 1 with
/// either sign). The same 14 as the ZIP 215 set of `ed25519-zebra` (`tests/small_order.rs`:
/// `EIGHT_TORSION` and the first six of `util::non_canonical_point_encodings`).
fn small_order_encodings() -> Vec<[u8; 32]> {
    let mut all = Vec::new();
    for y in SMALL_ORDER_Y {
        let y = bytes32(y);
        all.push(y);
        all.push(negative(y));
    }
    for y in NON_CANONICAL_Y_SMALL {
        all.push(above_prime(y, false));
        all.push(above_prime(y, true));
    }
    assert_eq!(all.len(), 14);
    all
}

/// A known answer whose public key and `R` both have the sign bit (bit 255) set: seed `[3; 32]`
/// and `MESSAGE`, made with `ed25519-dalek 3.0.0` and recomputed independently by the RFC 8032
/// §5.1.6 algorithm outside the library. The strict checks clear the sign bit before they
/// compare `y`, so a point with odd `x` is accepted.
const SIGN_BIT_PUBLIC: &str = "ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1";
const SIGN_BIT_SIGNATURE: &str = "bf93bb71420503f4ce5b52bd4768ffbd7872c2fa70b3165cae9290323de85bae\
                                  44dce8943fad232b2f4c1a7b9b4027baeeb748e8da80eb92ac87c7d67944760d";

#[test]
fn a_key_and_r_with_the_sign_bit_set_verify() {
    let public = unhex(SIGN_BIT_PUBLIC);
    let signature = unhex(SIGN_BIT_SIGNATURE);
    assert_eq!(public[31] & 0x80, 0x80);
    assert_eq!(signature[31] & 0x80, 0x80);
    let library = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
    assert_eq!(library.verifying_key().to_bytes().to_vec(), public);
    assert_eq!(library.sign(MESSAGE).to_bytes().to_vec(), signature);
    assert_eq!(verify(&public, MESSAGE, &signature), Ok(()));
}

#[test]
fn s_at_or_above_the_order_is_refused_though_the_equation_holds() {
    let public = unhex(PUBLIC);
    let (r, s) = kat_halves();
    // S + L: [S + L]B = [S]B, so the equation still holds; S < L < 2^253 leaves no carry out.
    let s_plus_l = le_add(&s, &ORDER);
    assert!(s_plus_l[31] < 0x20);
    assert_eq!(
        verify(&public, MESSAGE, &signature(&r, &s_plus_l)),
        Err(Refusal::S)
    );
    assert_eq!(
        verify(&public, MESSAGE, &signature(&r, &ORDER)),
        Err(Refusal::S)
    );
    assert_eq!(
        verify(&public, MESSAGE, &signature(&r, &[0xff; 32])),
        Err(Refusal::S)
    );
    // The control: the same R and S below L verify.
    assert_eq!(verify(&public, MESSAGE, &signature(&r, &s)), Ok(()));
}

#[test]
fn a_small_order_r_is_refused() {
    let public = unhex(PUBLIC);
    let (_, s) = kat_halves();
    // The ten encodings of the five `y`, both signs; the `R` check runs before the `S` check.
    for y in SMALL_ORDER_Y {
        for r in [bytes32(y), negative(bytes32(y))] {
            assert_eq!(
                verify(&public, MESSAGE, &signature(&r, &s)),
                Err(Refusal::R),
                "R {}",
                hex(&r)
            );
        }
    }
}

#[test]
fn a_non_canonical_r_is_refused() {
    let public = unhex(PUBLIC);
    let (_, s) = kat_halves();
    // The non-canonical identity (`y` = p + 1) and the negative zero (`y` = 1, sign set).
    let identity = bytes32("eeffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
    let negative_zero = bytes32("0100000000000000000000000000000000000000000000000000000000000080");
    assert_eq!(identity, above_prime(1, false));
    for r in [identity, negative_zero] {
        assert_eq!(
            verify(&public, MESSAGE, &signature(&r, &s)),
            Err(Refusal::R)
        );
    }
    // `y` + p of points not of small order: the library decompresses them. Every one of the
    // ten `y` decodes to a point of mixed order (computed offline: [L]P is not the identity),
    // so since the amendment of 2026-12-01 the order test refuses them as `R` too, and the
    // canonical check is no longer their only barrier. The non-canonical identity above is
    // the vector that pins the canonical check alone: the identity is torsion-free.
    for y in NON_CANONICAL_Y_LARGE {
        for sign in [false, true] {
            let r = above_prime(y, sign);
            assert!(ed25519_dalek::VerifyingKey::from_bytes(&r).is_ok());
            assert_eq!(
                verify(&public, MESSAGE, &signature(&r, &s)),
                Err(Refusal::R),
                "R {}",
                hex(&r)
            );
        }
    }
}

#[test]
fn a_small_order_key_is_refused_though_the_equation_holds() {
    // The identity key, R the identity, S = 0: [0]B = O + [k]O for every message, so the
    // cofactorless equation holds and only the strict key check refuses.
    let identity = bytes32(SMALL_ORDER_Y[1]);
    let forged = signature(&identity, &[0; 32]);
    for message in [MESSAGE, b"" as &[u8], b"any message"] {
        assert!(equation_holds(&identity, message, &forged));
        assert_eq!(verify(&identity, message, &forged), Err(Refusal::Key));
    }
    // The ZIP 215 small-order set: every encoding of a small-order point as `A` and as `R`,
    // `S` = 0 (196 signatures, all valid under the cofactored equation, message "Zcash").
    // Source: ed25519-zebra, `tests/small_order.rs` (`SMALL_ORDER_SIGS`),
    // https://github.com/ZcashFoundation/ed25519-zebra at 372cb1d1d08933eefe5d0cf0b377a1813f62de80.
    let encodings = small_order_encodings();
    let mut held = 0;
    for a in &encodings {
        for r in &encodings {
            let forged = signature(r, &[0; 32]);
            if equation_holds(a, b"Zcash", &forged) {
                held += 1;
            }
            assert_eq!(
                verify(a, b"Zcash", &forged),
                Err(Refusal::Key),
                "A {} R {}",
                hex(a),
                hex(r)
            );
        }
    }
    // The library's non-strict, cofactorless `verify` takes exactly 12 of the 196 (those whose
    // `R` is the canonical encoding of -[k]A); they are refused all the same. The count was
    // recomputed independently from the curve arithmetic, outside the library.
    assert_eq!(held, 12);
}

#[test]
fn a_non_canonical_key_is_refused() {
    let (r, s) = kat_halves();
    let kat = signature(&r, &s);
    // `y` + p of points not of small order: the library takes each as a key. All are of mixed
    // order, so the order test (amendment of 2026-12-01) refuses them as `Key` too.
    for y in NON_CANONICAL_Y_LARGE {
        for sign in [false, true] {
            let key = above_prime(y, sign);
            assert!(ed25519_dalek::VerifyingKey::from_bytes(&key).is_ok());
            assert_eq!(
                verify(&key, MESSAGE, &kat),
                Err(Refusal::Key),
                "A {}",
                hex(&key)
            );
        }
    }
    // `y` = p - 1 with the sign bit set (a non-canonical order-2 point), and `y` = p.
    for key in [negative(bytes32(SMALL_ORDER_Y[4])), above_prime(0, false)] {
        assert_eq!(verify(&key, MESSAGE, &kat), Err(Refusal::Key));
    }
}

/// The twelve vectors of "Taming the many EdDSAs" (Chalkias, Garillot, Nikolaenko, SSR 2020),
/// `cases.json` of https://github.com/novifinancial/ed25519-speccheck at
/// 65519336fda78a3d016e947df6d82848aca0c9da (SHA-256 of the file
/// 08e47a36d9aead288664930505584f353fff113ab854f2800db1e4f5b3540450): message, key,
/// signature, and the answer of the strict rule of ADR 0122 rule 38 as amended on 2026-12-01
/// (keys and `R` of prime order). The key check runs first, so a mixed-order key is refused as
/// `Key` whatever its `R` and `S` (cases 2 to 5, 8 and 9: their keys are of mixed order).
const SPECCHECK: [(&str, &str, &str, Result<(), Refusal>); 12] = [
    // 0: small A and small R, S = 0.
    (
        "8c93255d71dcab10e8f379c26200f3c7bd5f09d9bc3068d3ef4edeb4853022b6",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a0000000000000000000000000000000000000000000000000000000000000000",
        Err(Refusal::Key),
    ),
    // 1: small A only.
    (
        "9bd9f44f4dcc75bd531b56b2cd280b0bb38fc1cd6d1230e14861d861de092e79",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
        "f7badec5b8abeaf699583992219b7b223f1df3fbbea919844e3f7c554a43dd43a5bb704786be79fc476f91d3f3f89b03984d8068dcf1bb7dfc6637b45450ac04",
        Err(Refusal::Key),
    ),
    // 2: small R; A of mixed order (speccheck's "mixed"), so refused for the key first.
    (
        "aebf3f2601a0c8c5d39cc7d8911642f740b78168218da8471772b35f9d35b9ab",
        "f7badec5b8abeaf699583992219b7b223f1df3fbbea919844e3f7c554a43dd43",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa8c4bd45aecaca5b24fb97bc10ac27ac8751a7dfe1baff8b953ec9f5833ca260e",
        Err(Refusal::Key),
    ),
    // 3: A and R of mixed order (neither small nor prime), the cofactorless equation holds.
    // Accepted by rule 38 as first written; refused for its key since the amendment of
    // 2026-12-01 (#2508).
    (
        "9bd9f44f4dcc75bd531b56b2cd280b0bb38fc1cd6d1230e14861d861de092e79",
        "cdb267ce40c5cd45306fa5d2f29731459387dbf9eb933b7bd5aed9a765b88d4d",
        "9046a64750444938de19f227bb80485e92b83fdb4b6506c160484c016cc1852f87909e14428a7a1d62e9f22f3d3ad7802db02eb2e688b6c52fcd6648a98bd009",
        Err(Refusal::Key),
    ),
    // 4: mixed order, only the cofactored equation holds; refused for the mixed-order key.
    (
        "e47d62c63f830dc7a6851a0b1f33ae4bb2f507fb6cffec4011eaccd55b53f56c",
        "cdb267ce40c5cd45306fa5d2f29731459387dbf9eb933b7bd5aed9a765b88d4d",
        "160a1cb0dc9c0258cd0a7d23e94d8fa878bcb1925f2c64246b2dee1796bed5125ec6bc982a269b723e0668e540911a9a6a58921d6925e434ab10aa7940551a09",
        Err(Refusal::Key),
    ),
    // 5: mixed-order A, only the cofactored equation holds (with 8h pre-reduced); refused for
    // the key.
    (
        "e47d62c63f830dc7a6851a0b1f33ae4bb2f507fb6cffec4011eaccd55b53f56c",
        "cdb267ce40c5cd45306fa5d2f29731459387dbf9eb933b7bd5aed9a765b88d4d",
        "21122a84e0b5fca4052f5b1235c80a537878b38f3142356b2c2384ebad4668b7e40bc836dac0f71076f9abe3a53f9c03c1ceeeddb658d0030494ace586687405",
        Err(Refusal::Key),
    ),
    // 6: S > L.
    (
        "85e241a07d148b41e47d62c63f830dc7a6851a0b1f33ae4bb2f507fb6cffec40",
        "442aad9f089ad9e14647b1ef9099a1ff4798d78589e66f28eca69c11f582a623",
        "e96f66be976d82e60150baecff9906684aebb1ef181f67a7189ac78ea23b6c0e547f7690a0e2ddcd04d87dbc3490dc19b3b3052f7ff0538cb68afb369ba3a514",
        Err(Refusal::S),
    ),
    // 7: S >> L.
    (
        "85e241a07d148b41e47d62c63f830dc7a6851a0b1f33ae4bb2f507fb6cffec40",
        "442aad9f089ad9e14647b1ef9099a1ff4798d78589e66f28eca69c11f582a623",
        "8ce5b96c8f26d0ab6c47958c9e68b937104cd36e13c33566acd2fe8d38aa19427e71f98a473474f2f13f06f97c20d58cc3f54b8bd0d272f42b695dd7e89a8c22",
        Err(Refusal::S),
    ),
    // 8: non-canonical small-order R, reduced for the hash; A of mixed order, refused first.
    (
        "9bedc267423725d473888631ebf45988bad3db83851ee85c85e241a07d148b41",
        "f7badec5b8abeaf699583992219b7b223f1df3fbbea919844e3f7c554a43dd43",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff03be9678ac102edcd92b0210bb34d7428d12ffc5df5f37e359941266a4e35f0f",
        Err(Refusal::Key),
    ),
    // 9: non-canonical small-order R, not reduced for the hash; A of mixed order, refused
    // first.
    (
        "9bedc267423725d473888631ebf45988bad3db83851ee85c85e241a07d148b41",
        "f7badec5b8abeaf699583992219b7b223f1df3fbbea919844e3f7c554a43dd43",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffca8c5b64cd208982aa38d4936621a4775aa233aa0505711d8fdcfdaa943d4908",
        Err(Refusal::Key),
    ),
    // 10: non-canonical small-order A, reduced for the hash.
    (
        "e96b7021eb39c1a163b6da4e3093dcd3f21387da4cc4572be588fafae23c155b",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "a9d55260f765261eb9b84e106f665e00b867287a761990d7135963ee0a7d59dca5bb704786be79fc476f91d3f3f89b03984d8068dcf1bb7dfc6637b45450ac04",
        Err(Refusal::Key),
    ),
    // 11: non-canonical small-order A, not reduced for the hash.
    (
        "39a591f5321bbe07fd5a23dc2f39d025d74526615746727ceefd6e82ae65c06f",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "a9d55260f765261eb9b84e106f665e00b867287a761990d7135963ee0a7d59dca5bb704786be79fc476f91d3f3f89b03984d8068dcf1bb7dfc6637b45450ac04",
        Err(Refusal::Key),
    ),
];

#[test]
fn the_speccheck_vectors_get_the_strict_answer() {
    for (case, (message, key, signature, expected)) in SPECCHECK.iter().enumerate() {
        let message = unhex(message);
        let key = bytes32(key);
        let signature = unhex(signature);
        assert_eq!(
            verify(&key, &message, &signature),
            *expected,
            "speccheck case {case}"
        );
    }
    // Cases 0, 1, 2 and 11 pass the cofactorless equation of the library's non-strict
    // `verify` (the paper's table, row "Dalek"); only the strict checks refuse them.
    for case in [0, 1, 2, 11] {
        let (message, key, signature, _) = SPECCHECK[case];
        assert!(
            equation_holds(&bytes32(key), &unhex(message), &unhex(signature)),
            "speccheck case {case}"
        );
    }
}

/// Lowercase hex, for assertion messages.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
