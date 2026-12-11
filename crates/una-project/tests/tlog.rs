//! The verification of a registry's documents (ADR 0122 rules 35 to 39): Merkle proofs and their
//! scaling, strict Ed25519, signed notes, checkpoints, cosignatures and witness time.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::HashMap;

use ed25519_dalek::{Signer, SigningKey};
use pretty_assertions::assert_eq;
use una_project::tlog::ed25519::{Refusal, verify};
use una_project::tlog::merkle::{
    Hash, consistency_proof, inclusion_proof, leaf_hash, node_hash, root, verify_consistency,
    verify_inclusion,
};
use una_project::tlog::note::{Key, base64, encode_base64, parse_checkpoint, parse_note};
use una_project::tlog::witness::{
    Cosigned, Problem, checkpoint_time, fresh, logged_at, monotonic, waited,
};

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn leaves(n: usize) -> Vec<Hash> {
    (0..n)
        .map(|i| leaf_hash(format!("entry {i}").as_bytes()))
        .collect()
}

#[test]
fn inclusion_proofs_verify_for_every_leaf_and_no_other() {
    for n in 1..=33 {
        let leaves = leaves(n);
        let top = root(&leaves);
        for index in 0..n {
            let proof = inclusion_proof(index, &leaves);
            assert!(verify_inclusion(
                index as u64,
                n as u64,
                &leaves[index],
                &proof,
                &top
            ));
            // Another leaf, or a changed hash of the proof, fails.
            let other = leaf_hash(b"other");
            assert!(!verify_inclusion(
                index as u64,
                n as u64,
                &other,
                &proof,
                &top
            ));
            if let Some(first) = proof.first() {
                let mut bad = proof.clone();
                bad[0] = node_hash(first, first);
                assert!(!verify_inclusion(
                    index as u64,
                    n as u64,
                    &leaves[index],
                    &bad,
                    &top
                ));
            }
        }
        assert!(!verify_inclusion(n as u64, n as u64, &leaves[0], &[], &top));
    }
}

#[test]
fn consistency_proofs_verify_for_every_prefix_and_catch_a_fork() {
    for n in 1..=33 {
        let leaves = leaves(n);
        let top = root(&leaves);
        for m in 0..=n {
            let proof = consistency_proof(m, &leaves);
            let prefix = root(&leaves[..m]);
            assert!(
                verify_consistency(m as u64, n as u64, &prefix, &top, &proof),
                "{m} -> {n}"
            );
            if 0 < m && m < n {
                // A fork: the same size with one entry rewritten.
                let mut forked = leaves.clone();
                forked[m - 1] = leaf_hash(b"rewritten");
                let forked_prefix = root(&forked[..m]);
                assert!(!verify_consistency(
                    m as u64,
                    n as u64,
                    &forked_prefix,
                    &top,
                    &proof
                ));
            }
        }
        assert!(!verify_consistency(n as u64 + 1, n as u64, &top, &top, &[]));
    }
}

/// The root of a tree of `n` identical leaves of hash `leaf`, by the recursion of RFC 9162
/// with a memo, O(log n).
fn same_root(n: u64, leaf: &Hash, memo: &mut HashMap<u64, Hash>) -> Hash {
    if n == 1 {
        return *leaf;
    }
    if let Some(hash) = memo.get(&n) {
        return *hash;
    }
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    let hash = node_hash(&same_root(k, leaf, memo), &same_root(n - k, leaf, memo));
    memo.insert(n, hash);
    hash
}

/// The inclusion proof of `index` in a tree of `n` identical leaves.
fn same_proof(index: u64, n: u64, leaf: &Hash, memo: &mut HashMap<u64, Hash>) -> Vec<Hash> {
    if n <= 1 {
        return Vec::new();
    }
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    if index < k {
        let mut proof = same_proof(index, k, leaf, memo);
        proof.push(same_root(n - k, leaf, memo));
        proof
    } else {
        let mut proof = same_proof(index - k, n - k, leaf, memo);
        proof.push(same_root(k, leaf, memo));
        proof
    }
}

/// Proofs on logs of 2^10 to 2^30 leaves: the work, one hash per element of the proof, grows by
/// one hash per doubling (ADR 0122, Costs).
#[test]
fn inclusion_proofs_grow_by_one_hash_per_doubling() {
    let leaf = leaf_hash(b"x");
    let mut memo = HashMap::new();
    let mut lengths = Vec::new();
    for bits in 10..=30u32 {
        let n = 1u64 << bits;
        let index = n / 3;
        let proof = same_proof(index, n, &leaf, &mut memo);
        let top = same_root(n, &leaf, &mut memo);
        assert!(verify_inclusion(index, n, &leaf, &proof, &top));
        lengths.push(proof.len());
    }
    for pair in lengths.windows(2) {
        assert_eq!(pair[1], pair[0] + 1);
    }
    assert_eq!(lengths[0], 10);
}

/// RFC 8032 §7.1, tests 1 to 3: secret key, public key, message, signature.
const RFC_8032: [(&str, &str, &str, &str); 3] = [
    (
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        "",
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    ),
    (
        "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
        "72",
        "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
    ),
    (
        "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
        "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        "af82",
        "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
    ),
];

#[test]
fn rfc_8032_vectors_verify_and_sign_alike() {
    for (secret, public, message, signature) in RFC_8032 {
        let (public, message, signature) = (hex(public), hex(message), hex(signature));
        assert_eq!(verify(&public, &message, &signature), Ok(()));
        let key = SigningKey::from_bytes(&hex(secret).try_into().unwrap());
        assert_eq!(key.verifying_key().to_bytes().to_vec(), public);
        assert_eq!(key.sign(&message).to_bytes().to_vec(), signature);
        // Any changed bit of the message, `R` or `S` fails.
        let mut other = message.clone();
        other.push(0);
        assert!(verify(&public, &other, &signature).is_err());
        for byte in [0, 31, 32, 63] {
            let mut flipped = signature.clone();
            flipped[byte] ^= 1;
            assert!(verify(&public, &message, &flipped).is_err(), "byte {byte}");
        }
    }
}

#[test]
fn every_small_order_encoding_is_refused_as_key_and_as_r() {
    let (_, public, message, signature) = RFC_8032[0];
    let (public, message, signature) = (hex(public), hex(message), hex(signature));
    // The y of each point of small order, both signs: 0, 1, the two of order 8, p - 1.
    let small = [
        "0000000000000000000000000000000000000000000000000000000000000000",
        "0100000000000000000000000000000000000000000000000000000000000000",
        "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    ];
    for y in small {
        for sign in [0u8, 0x80] {
            let mut point = hex(y);
            point[31] |= sign;
            assert_eq!(
                verify(&point, &message, &signature),
                Err(Refusal::Key),
                "{y}"
            );
            let mut forged = signature.clone();
            forged[..32].copy_from_slice(&point);
            assert_eq!(verify(&public, &message, &forged), Err(Refusal::R), "{y}");
        }
    }
    // A non-canonical encoding, y = p, of the identity.
    let p = hex("edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
    assert_eq!(verify(&p, &message, &signature), Err(Refusal::Key));
}

#[test]
fn ed25519_follows_rfc_8032_strictly() {
    let key = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
    let signature = hex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    );
    assert_eq!(verify(&key, b"", &signature), Ok(()));
    assert_eq!(verify(&key, b"x", &signature), Err(Refusal::Equation));
    // S + L, the same signature with a non-canonical S, is refused before the equation.
    let mut s_plus_l = signature.clone();
    let order = hex("edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010");
    let mut carry = 0u16;
    for i in 0..32 {
        let total = u16::from(s_plus_l[32 + i]) + u16::from(order[i]) + carry;
        s_plus_l[32 + i] = (total & 0xff) as u8;
        carry = total >> 8;
    }
    assert_eq!(verify(&key, b"", &s_plus_l), Err(Refusal::S));
    // A small-order key or R.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    assert_eq!(verify(&identity, b"", &signature), Err(Refusal::Key));
    let mut small_r = signature.clone();
    small_r[..32].copy_from_slice(&identity);
    assert_eq!(verify(&key, b"", &small_r), Err(Refusal::R));
    assert_eq!(verify(&key[..31], b"", &signature), Err(Refusal::Length));
    assert_eq!(verify(&key, b"", &signature[..63]), Err(Refusal::Length));
}

fn keypair(seed: u8, name: &str) -> (SigningKey, Key) {
    let pair = SigningKey::from_bytes(&[seed; 32]);
    let public: [u8; 32] = pair.verifying_key().to_bytes();
    (
        pair,
        Key {
            name: name.to_owned(),
            public,
        },
    )
}

fn sign_line(pair: &SigningKey, key: &Key, text: &str) -> String {
    let mut bytes = key.id().to_vec();
    bytes.extend_from_slice(&pair.sign(text.as_bytes()).to_bytes());
    format!("\u{2014} {} {}\n", key.name, encode_base64(&bytes))
}

fn cosign_line(pair: &SigningKey, key: &Key, text: &str, time: u64) -> String {
    let message = format!("cosignature/v1\ntime {time}\n{text}");
    let mut bytes = key.cosignature_id().to_vec();
    bytes.extend_from_slice(&time.to_be_bytes());
    bytes.extend_from_slice(&pair.sign(message.as_bytes()).to_bytes());
    format!("\u{2014} {} {}\n", key.name, encode_base64(&bytes))
}

#[test]
fn signed_notes_and_checkpoints() {
    let (log_pair, log) = keypair(1, "itaty.test/log");
    let (_, other) = keypair(2, "itaty.test/log");
    let (w_pair, witness) = keypair(3, "witness.test");
    let top = root(&leaves(5));
    let text = format!("itaty.test/log\n5\n{}\n", encode_base64(&top));
    let document = format!(
        "{text}\n{}{}",
        sign_line(&log_pair, &log, &text),
        cosign_line(&w_pair, &witness, &text, 1_700_000_000)
    );
    let note = parse_note(&document).unwrap();
    assert!(note.signed_by(&log));
    assert!(!note.signed_by(&other), "another key of the same name");
    assert_eq!(note.signers(&[log.clone(), log.clone(), other]), 1);
    assert_eq!(note.cosignature(&witness), Some(1_700_000_000));
    assert_eq!(note.cosignature(&log), None);
    let checkpoint = parse_checkpoint(&note.text).unwrap();
    assert_eq!(checkpoint.size, 5);
    assert_eq!(checkpoint.root, top);
    // A changed text no longer verifies.
    let tampered = parse_note(&document.replacen("\n5\n", "\n6\n", 1)).unwrap();
    assert!(!tampered.signed_by(&log));
    assert_eq!(tampered.cosignature(&witness), None);
    for bad in [
        "a\n5\n",
        "itaty.test/log\n05\nAAAA\n",
        "itaty.test/log\n5\nnot base64\n",
        "itaty.test/log\n5\nAAAA\n",
    ] {
        assert!(parse_checkpoint(bad).is_err(), "{bad:?}");
    }
    assert!(parse_note("text\n").is_err());
    assert!(parse_note("text\n\n- name AAAAAA==\n").is_err());
    assert!(parse_note("te\u{7}xt\n\n\u{2014} name AAAAAAAA\n").is_err());
}

#[test]
fn base64_is_canonical() {
    for bytes in [&b""[..], b"A", b"AB", b"ABC", b"ABCD"] {
        assert_eq!(base64(&encode_base64(bytes)).unwrap(), bytes);
    }
    assert_eq!(base64("QQ=="), Some(b"A".to_vec()));
    assert_eq!(base64("QR=="), None, "unused bits set");
    assert_eq!(base64("QQ="), None);
    assert_eq!(base64("Q==="), None);
    assert_eq!(base64("QQ==QQ=="), None);
    assert_eq!(base64("QQ-_"), None);
}

fn c(witness: &str, size: u64, time: u64) -> Cosigned {
    Cosigned {
        witness: witness.to_owned(),
        size,
        time,
    }
}

#[test]
fn witness_time_resists_fewer_than_the_threshold() {
    // Three of five witnesses; one back-dates its cosignatures of the entry's first checkpoint.
    let seen = [
        c("a", 10, 1000),
        c("b", 10, 1001),
        c("c", 10, 1002),
        c("d", 10, 1003),
        c("liar", 10, 1),
        c("a", 20, 2000),
    ];
    assert_eq!(logged_at(5, &seen, 3), Ok(1001));
    // An entry the first checkpoint does not include is logged by the later ones only.
    assert_eq!(logged_at(15, &seen, 1), Ok(2000));
    assert_eq!(
        logged_at(15, &seen, 3),
        Err(Problem::TooFew {
            found: 1,
            needed: 3
        })
    );
    // One forward-dating witness cannot make a checkpoint look later.
    let checkpoint = [
        c("a", 30, 5000),
        c("b", 30, 5001),
        c("c", 30, 5002),
        c("liar", 30, 999_999),
    ];
    assert_eq!(checkpoint_time(&checkpoint, 3), Ok(5001));
    assert_eq!(waited(1001, 5001), 4000);
    assert_eq!(waited(5001, 1001), 0);
    assert_eq!(
        monotonic(&[c("a", 10, 100), c("a", 20, 50)]),
        Err(Problem::Decreasing {
            witness: "a".to_owned()
        })
    );
    assert_eq!(monotonic(&seen), Ok(()));
    assert_eq!(fresh(5001, 5001 + 3600, 86_400, 3600), Ok(true));
    assert_eq!(fresh(5001, 5001 + 90_000, 86_400, 3600), Ok(false));
    assert_eq!(fresh(10_000, 5000, 86_400, 3600), Err(5000));
}

const STATEMENT: &str = "ita-release/1
source itaty
name acme/ledger
version 0.3.1
previous 47755 sha256:aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04
digest sha256:3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f3b1f
manifest sha256:77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa77aa
edition 0.4
needs itaty json 2.1.0
needs itaty text_utf8 1.0.3
authority Http[get], ledger.store.Store[find, put]
trust modules ledger.keys
";

#[test]
fn release_statements_parse_strictly() {
    use una_project::tlog::release::{parse_statement, within};
    let statement = parse_statement(STATEMENT).unwrap();
    assert_eq!(statement.name, "acme/ledger");
    assert_eq!(statement.previous.as_ref().unwrap().index, 47755);
    assert_eq!(statement.needs.len(), 2);
    assert_eq!(statement.authority.len(), 2);
    assert!(statement.trust.contains("ledger.keys"));
    let first = STATEMENT.replacen(
        "previous 47755 sha256:aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04aa04",
        "previous none",
        1,
    );
    assert!(parse_statement(&first).unwrap().previous.is_none());
    for (from, to) in [
        ("ita-release/1", "ita-release/2"),
        ("needs itaty json", "needs other json"),
        ("needs itaty text_utf8 1.0.3\n", ""),
        ("Http[get]", "Http[get, get]"),
        (
            "trust modules ledger.keys\n",
            "trust modules ledger.keys\nextra\n",
        ),
        ("version 0.3.1", "version 0.3"),
        ("digest sha256:3b1f", "digest sha256:XX1f"),
    ] {
        let changed = STATEMENT.replacen(from, to, 1);
        if from == "needs itaty text_utf8 1.0.3\n" {
            // One need fewer is still a statement.
            assert!(parse_statement(&changed).is_ok());
            continue;
        }
        assert!(parse_statement(&changed).is_err(), "{from} -> {to}");
    }
    // Rule 26: authority and trust may only shrink within an identity.
    let wider = parse_statement(&STATEMENT.replacen("Http[get]", "Http[get, post]", 1)).unwrap();
    assert!(within(&statement, &wider).is_ok());
    assert!(
        within(&wider, &statement)
            .unwrap_err()
            .contains("Http[post]")
    );
    let mailer = parse_statement(&STATEMENT.replacen(
        "authority Http[get], ledger.store.Store[find, put]",
        "authority Mail[send]",
        1,
    ))
    .unwrap();
    assert!(within(&mailer, &statement).unwrap_err().contains("`Mail`"));
    let trusting =
        parse_statement(&STATEMENT.replacen("ledger.keys", "ledger.keys, ledger.more", 1)).unwrap();
    assert!(
        within(&trusting, &statement)
            .unwrap_err()
            .contains("ledger.more")
    );
    let none = parse_statement(&STATEMENT.replacen(
        "authority Http[get], ledger.store.Store[find, put]",
        "authority none",
        1,
    ))
    .unwrap();
    assert!(none.authority.is_empty());
}

#[test]
fn a_release_statement_names_a_package() {
    // #2676: the reader took any text on the `name` line, the gap #2674 closed for yanks and
    // advisories. A statement about a name that is not a package name (ADR 0122 rules 6 and
    // 44) is refused when it is read, whatever later step would compare it.
    use una_project::tlog::release::parse_statement;
    let named = |name: &str| STATEMENT.replacen("name acme/ledger", &format!("name {name}"), 1);
    let longest = format!("{}/{}", "o".repeat(39), "n".repeat(64));
    for good in [
        "ledger",
        "acme/ledger",
        "ab/text_utf8",
        "l",
        "a1/l2_b3",
        longest.as_str(),
    ] {
        assert_eq!(
            parse_statement(&named(good)).map(|s| s.name),
            Ok(good.to_owned()),
            "{good}"
        );
    }
    let owner_too_long = format!("{}/ledger", "o".repeat(40));
    let name_too_long = format!("acme/{}", "n".repeat(65));
    for bad in [
        "",
        " ",
        "/",
        "acme/",
        "/ledger",
        "Ledger",
        "acme/Ledger",
        "acme/ledger/x",
        "acme//ledger",
        "a/ledger",
        "led ger",
        "ledger ",
        "ledger_",
        "le__dger",
        "9ledger",
        "_ledger",
        "owner:acme",
        "acme:ledger",
        "acme/le\u{202e}dger",
        "acme/l\u{e9}dger",
        "acme/ledger\r",
        owner_too_long.as_str(),
        name_too_long.as_str(),
    ] {
        assert!(parse_statement(&named(bad)).is_err(), "release of `{bad}`");
    }
}

#[test]
fn a_release_statement_needs_packages_of_a_source() {
    // #2733: the reader checked `name` (#2676) but took any space-free text as a need's name
    // and any text as the source. Each `needs` name is a package name by the rule of `name`,
    // its version a full version (`spec/30 §11` rule 6), and the source a name that
    // `publish to` could write: `itaty`, or a lowercase word of 1 to 64 bytes that is not
    // `path`, `git` or `workspace` (`spec/30 §2`, §3 rule 2).
    use una_project::tlog::release::parse_statement;
    let base = STATEMENT.replacen("needs itaty text_utf8 1.0.3\n", "", 1);
    let needing = |line: &str| base.replacen("needs itaty json 2.1.0", line, 1);
    let longest = format!("{}/{}", "o".repeat(39), "n".repeat(64));
    for (good, version) in [
        ("json", "2.1.0"),
        ("acme/json", "0.0.0"),
        ("l", "1.0.0-rc.1"),
        ("a1/l2_b3", "2147483647.0.1"),
        (longest.as_str(), "2.1.0"),
    ] {
        let read = parse_statement(&needing(&format!("needs itaty {good} {version}")));
        assert_eq!(
            read.map(|s| (s.needs[0].1.clone(), s.needs[0].2.to_string())),
            Ok((good.to_owned(), version.to_owned())),
            "needs {good} {version}"
        );
    }
    let owner_too_long = format!("{}/json", "o".repeat(40));
    let name_too_long = format!("acme/{}", "n".repeat(65));
    for bad in [
        "/",
        "acme/",
        "/json",
        "Json",
        "acme/Json",
        "acme/json/x",
        "acme//json",
        "a/json",
        "json_",
        "js__on",
        "9json",
        "_json",
        "owner:acme",
        "acme:json",
        "..",
        "../json",
        "acme/js\u{202e}on",
        "acme/j\u{e9}son",
        "json\r",
        owner_too_long.as_str(),
        name_too_long.as_str(),
    ] {
        assert!(
            parse_statement(&needing(&format!("needs itaty {bad} 2.1.0"))).is_err(),
            "needs `{bad}`"
        );
    }
    // The version of a need: three parts, no leading zero, no build metadata.
    for bad in [
        "2.1",
        "2",
        "02.1.0",
        "2147483648.0.0",
        "2.1.0+b",
        "2.1.0-",
        "2.1.0-01",
        "v2.1.0",
        "",
    ] {
        assert!(
            parse_statement(&needing(&format!("needs itaty json {bad}"))).is_err(),
            "version `{bad}`"
        );
    }
    // A missing or extra word, or a need's name twice, is still refused.
    for bad in [
        "needs itaty json",
        "needs itaty  json 2.1.0",
        "needs itaty json 2.1.0 x",
        "needs itaty json 2.1.0\nneeds itaty json 2.2.0",
    ] {
        assert!(parse_statement(&needing(bad)).is_err(), "`{bad}`");
    }

    // The source, and the source of every need with it.
    let sourced = |source: &str| {
        STATEMENT
            .replacen("source itaty", &format!("source {source}"), 1)
            .replace("needs itaty ", &format!("needs {source} "))
    };
    let longest_source = "s".repeat(64);
    for good in [
        "itaty",
        "acme",
        "a",
        "test",
        "corp_2",
        longest_source.as_str(),
    ] {
        assert_eq!(
            parse_statement(&sourced(good)).map(|s| s.source),
            Ok(good.to_owned()),
            "source {good}"
        );
    }
    let source_too_long = "s".repeat(65);
    for bad in [
        "",
        "path",
        "git",
        "workspace",
        "Itaty",
        "acme_",
        "ac__me",
        "9acme",
        "_acme",
        "q.c[me",
        "owner:acme",
        "acme/corp",
        "..",
        "https://acme.example",
        "ac\u{e9}me",
        "acme\r",
        source_too_long.as_str(),
    ] {
        assert!(parse_statement(&sourced(bad)).is_err(), "source `{bad}`");
    }
}

#[test]
fn a_release_statement_names_and_needs_no_reserved_package() {
    // #2742: ADR 0122 rule 45 (`spec/30 §3` rule 1) on the statement's own name and on each
    // need's name: the last segment is not a reserved name and has not the skeleton of one.
    // The registry already compares the statement with the archive's ita.una, which refuses
    // such names, so this is defense in depth.
    use una_project::tlog::release::parse_statement;
    let named = |name: &str| STATEMENT.replacen("name acme/ledger", &format!("name {name}"), 1);
    let base = STATEMENT.replacen("needs itaty text_utf8 1.0.3\n", "", 1);
    let needing =
        |name: &str| base.replacen("needs itaty json ", &format!("needs itaty {name} "), 1);
    // The accepted twins: near a reserved name, with another skeleton.
    for good in [
        "acme/stdx",
        "acme/stdlib",
        "acme/tester",
        "acme/una_kit",
        "http_client",
        "modules",
    ] {
        assert_eq!(
            parse_statement(&named(good)).map(|s| s.name),
            Ok(good.to_owned()),
            "release of {good}"
        );
        assert_eq!(
            parse_statement(&needing(good)).map(|s| s.needs[0].1.clone()),
            Ok(good.to_owned()),
            "needs {good}"
        );
    }
    for bad in [
        "std",
        "acme/std",
        "acme/s7d",
        "acme/s_t_d",
        "prelude",
        "acme/p_r_e_l_u_d_e",
        "acme/module",
        "acme/test",
        "acme/var",
        "acme/h77p",
        "acme/c0nsole",
        "acme/itauna",
        "acme/vvorkspace",
    ] {
        let read = parse_statement(&named(bad));
        assert!(
            read.as_ref().is_err_and(|why| why.contains("reserved")),
            "release of `{bad}`: {read:?}"
        );
        let read = parse_statement(&needing(bad));
        assert!(
            read.as_ref().is_err_and(|why| why.contains("reserved")),
            "needs `{bad}`: {read:?}"
        );
    }
}

/// Root metadata of `version`, its root keys `roots` (seeds), signed by the seeds `signers`.
fn root_document(version: u64, expires: u64, roots: &[u8], signers: &[u8]) -> String {
    let key = |seed: u8, name: &str| {
        let (_, key) = keypair(seed, name);
        format!("key {} {}", key.name, encode_base64(&key.public))
    };
    let mut text =
        format!("ita-root/1\nsource test\nversion {version}\nexpires {expires}\nroot 2\n");
    for seed in roots {
        text.push_str(&key(*seed, &format!("root.{seed}")));
        text.push('\n');
    }
    text.push_str(&format!(
        "log test.log {}\n",
        encode_base64(&keypair(90, "test.log").1.public)
    ));
    text.push_str("witnesses 1\n");
    text.push_str(&key(91, "witness.a"));
    text.push_str("\nsecurity 1\n");
    text.push_str(&key(92, "security.a"));
    text.push_str("\nitauna 1\n");
    text.push_str(&key(93, "itauna.a"));
    text.push('\n');
    let mut document = format!("{text}\n");
    for seed in signers {
        let (pair, key) = keypair(*seed, &format!("root.{seed}"));
        document.push_str(&sign_line(&pair, &key, &text));
    }
    document
}

#[test]
fn root_metadata_is_pinned_and_walked_by_thresholds() {
    use una_project::tlog::root::{digest, trust_first, walk};
    let first = root_document(1, 2_000, &[10, 11, 12], &[10, 11]);
    let root = trust_first(&first, &digest(&first)).unwrap();
    assert_eq!(root.root.threshold, 2);
    assert_eq!(root.witnesses.keys.len(), 1);
    assert!(trust_first(&first, "sha256:00").is_err(), "another pin");
    let unsigned = root_document(1, 2_000, &[10, 11, 12], &[10]);
    assert!(
        trust_first(&unsigned, &digest(&unsigned)).is_err(),
        "one signature of two"
    );
    // Version 2 rotates key 12 out for 13: signed by two keys of version 1 and two of its own.
    let second = root_document(2, 3_000, &[10, 11, 13], &[10, 13]);
    assert!(
        walk(&root, &[&second], 1_000).is_err(),
        "one of version 1's keys only"
    );
    let second = root_document(2, 3_000, &[10, 11, 13], &[10, 11]);
    let walked = walk(&root, &[&second], 2_500).unwrap();
    assert_eq!(walked.version, 2);
    // A passed version may have expired; the last may not.
    assert!(walk(&root, &[&second], 3_000).is_err());
    let skipping = root_document(3, 3_000, &[10, 11, 13], &[10, 11]);
    assert!(
        walk(&root, &[&skipping], 1_000).is_err(),
        "a version skipped"
    );
}

/// #2952: a release that starts running its callers' callbacks through a new `uses of` clause
/// needs authority its earlier release did not, as a new capability would (rule 26), the first
/// clause of an identity included.
#[test]
fn a_new_of_clause_is_wider_authority() {
    use una_project::tlog::release::{parse_statement, within};
    let with = |clauses: &str| {
        parse_statement(&STATEMENT.replacen(
            "authority Http[get], ledger.store.Store[find, put]",
            &format!("authority Http[get], ledger.store.Store[find, put], of[{clauses}]"),
            1,
        ))
        .unwrap()
    };
    let one = with("ledger.book.walk.step");
    let two = with("ledger.book.each.action, ledger.book.walk.step");
    assert!(within(&one, &two).is_ok());
    assert_eq!(
        within(&two, &one).unwrap_err(),
        "acme/ledger 0.3.1 runs what its callers pass through `of ledger.book.each.action`, which 0.3.1 did not"
    );
    // The first clause of an identity is growth too: `of[]` states that there is none, so a
    // minor release that adds one is refused, where `of[x]` on both sides is not.
    let empty = with("");
    assert_eq!(empty.authority.get("of"), Some(&Default::default()));
    assert!(
        within(&one, &empty)
            .unwrap_err()
            .contains("`of ledger.book.walk.step`")
    );
    assert!(within(&one, &one).is_ok());
    assert!(within(&empty, &one).is_ok());
    // A statement with no `of` key predates the clauses: it parses with no key, which a caller
    // fills from its archive before it compares (`spec/30 §14` rule 9, §16 rule 3).
    let legacy = parse_statement(STATEMENT).unwrap();
    assert!(!legacy.authority.contains_key("of"));
    // A statement with no `of` key after one with it hides its clauses: refused. The twin: two
    // statements with no key are compared as before.
    assert!(
        within(&legacy, &empty)
            .unwrap_err()
            .contains("states no `uses of` clause")
    );
    assert!(within(&legacy, &legacy).is_ok());
    // Only `of` may be empty.
    assert!(parse_statement(&STATEMENT.replacen("Http[get]", "Http[]", 1)).is_err());
}
