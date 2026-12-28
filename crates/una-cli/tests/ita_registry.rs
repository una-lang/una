//! `una ita publish`, `yank`, `audit`, `watch`, `bundle` and `unbundle` (ADR 0122 rules 33, 36,
//! 36.2 and 41 to 43, `spec/30 §15`).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;
#[path = "../../una-project/tests/support/registry.rs"]
mod support;

use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use support::{TestRegistry, keypair};
use una_project::client::{Point, Registry};
use una_project::content::File;
use una_project::registry::keyfile::SigningKey;
use una_project::registry::submit::{self, NameState, Submission};
use una_project::transport::Directory;
use una_project::tree::VerifiedTree;
use una_project::version::Version;

const MANIFEST: &str = "ita demo\n  version 0.1.0\n  edition 0.4\n";
const MODULE: &str = "module demo\n\npub one() -> Int = 1\n";

/// A fresh directory below the test's temporary directory.
fn scratch(group: &str, name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(group)
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A fresh package directory named `name`, with `ita.una` and one module.
fn package(name: &str, manifest: &str) -> PathBuf {
    let dir = scratch("ita-registry", name);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("ita.una"), manifest).unwrap();
    std::fs::write(dir.join("src/demo.una"), MODULE).unwrap();
    dir
}

/// Runs `una` with `args` and Itaoca at `itaoca`: the exit code, stdout and stderr.
fn una_in(args: &[&str], itaoca: &Path) -> (u8, String, String) {
    let store = itaoca.to_str().unwrap().to_owned();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let status = una_cli::run(
        args.iter().copied(),
        &mut stdout,
        &mut stderr,
        false,
        &|name| Ok((name == "UNA_ITAOCA").then(|| store.clone())),
        una_cli::Heap::unmeasured(),
    );
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

fn path(dir: &Path) -> &str {
    dir.to_str().unwrap()
}

/// The codes of a `--json` document.
fn codes_of(out: &str) -> Vec<String> {
    let document: serde_json::Value = serde_json::from_str(out).unwrap();
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect()
}

const DAY: u64 = 24 * 3600;

/// The local clock, as `una ita` reads it.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// The seeds and names of the owner `acme`'s keys: three, at the key floor with threshold 2.
const ACME_KEYS: [(u8, &str); 3] = [(60, "acme.laptop"), (66, "acme.desk"), (67, "acme.spare")];

/// A registry `acme`: the owner `acme` registered with its three keys ([`ACME_KEYS`]) at
/// threshold 2, its checkpoint cosigned `ago` seconds before now. Returns it and the signing
/// keys a publisher holds: the first two, which meet the threshold.
fn acme_with(ago: u64) -> (TestRegistry, Vec<SigningKey>) {
    let mut registry = TestRegistry::new("acme");
    let pairs: Vec<_> = ACME_KEYS
        .iter()
        .map(|(seed, name)| keypair(*seed, name))
        .collect();
    let keys: Vec<_> = pairs.iter().collect();
    registry.register_keys("acme", &keys, 2, &[], 0);
    registry.checkpoint(now() - ago);
    let signing = ACME_KEYS[..2]
        .iter()
        .map(|(seed, name)| SigningKey::from_secret(name, &[*seed; 32]).unwrap())
        .collect();
    (registry, signing)
}

/// The publisher's signing keys, as `submit` takes them.
fn signers(signing: &[SigningKey]) -> Vec<&SigningKey> {
    signing.iter().collect()
}

/// The registry's client at its latest checkpoint, read from its files as a mirror serves them.
fn client(registry: &TestRegistry) -> Registry<'static> {
    // The files live as long as the test: leaked on purpose, so the client may borrow them.
    let memory: &'static una_project::registry::bundle::Memory =
        Box::leak(Box::new(una_project::registry::bundle::Memory {
            source: "acme".to_owned(),
            files: registry.files.clone(),
        }));
    Registry::open(
        "acme",
        memory,
        &registry.pin(),
        &Point::Latest { now: now() },
        None,
    )
    .unwrap()
}

/// The registry logs a submission it found in `inbox`: the archive, as a blob, and the entry,
/// as the next entry about `name`.
fn log_submission(registry: &mut TestRegistry, inbox: &Path, submission: &Submission, name: &str) {
    let dir = inbox.join(submission.dir());
    if let Ok(archive) = std::fs::read(dir.join("archive")) {
        let digest = VerifiedTree::from_archive(&archive)
            .unwrap()
            .digest()
            .to_owned();
        let hex = digest.strip_prefix("sha256:").unwrap();
        registry
            .files
            .insert(format!("blobs/sha256/{hex}"), archive);
    }
    let entry = std::fs::read_to_string(dir.join("entry")).unwrap();
    registry.append(name, &entry);
}

/// The files of the release `acme/ledger` at `version`, with the module `ledger` given, as a
/// publisher's package holds them.
fn ledger_files_with(version: &str, module: &[u8], sections: &str) -> (String, Vec<File>) {
    let manifest = format!(
        "ita acme/ledger\n  version {version}\n  edition 0.4\n  about \"Ledgers\"\n  license \"Apache-2.0\"\n  publish to acme\n{sections}"
    );
    let files = vec![
        File {
            path: "ita.una".to_owned(),
            bytes: manifest.as_bytes().to_vec(),
        },
        File {
            path: "src/ledger.una".to_owned(),
            bytes: module.to_vec(),
        },
    ];
    (manifest, files)
}

/// A package that needs `acme/ledger 0.3` from `acme`, the registry written as a mirror beside
/// it, and an Itaoca whose `mirrors.una` lists it. Returns the package, the mirror and Itaoca.
fn project(name: &str, registry: &TestRegistry) -> (PathBuf, PathBuf, PathBuf) {
    let base = scratch("ita-registry-projects", name);
    let dir = base.join("demo");
    let mirror = base.join("mirror");
    let itaoca = base.join("itaoca");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(&itaoca).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "{MANIFEST}\nsources\n  acme \"https://ita.acme.example\"\n    root \"{}\"\n    owners acme\n\nneeds\n  acme/ledger 0.3 from acme\n",
            registry.pin()
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/demo.una"), MODULE).unwrap();
    registry.write(&mirror);
    std::fs::write(
        itaoca.join("mirrors.una"),
        format!("mirrors\n  acme\n    \"file://{}\"\n", mirror.display()),
    )
    .unwrap();
    (dir, mirror, itaoca)
}

/// A registry `acme` that holds `acme/ledger 0.3.1`, published through the library into a
/// directory and logged a month ago, and a fresh checkpoint.
fn published_registry(name: &str) -> (TestRegistry, Vec<SigningKey>, PathBuf) {
    published_registry_with(
        name,
        b"module ledger\n\npub total() -> Int = 3\n",
        &std::collections::BTreeMap::new(),
    )
}

/// [`published_registry`] with the module `ledger` and the statement's `authority` given.
fn published_registry_with(
    name: &str,
    module: &[u8],
    authority: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
) -> (TestRegistry, Vec<SigningKey>, PathBuf) {
    published_registry_sections(name, module, authority, "")
}

/// [`published_registry_with`] whose release's `ita.una` ends with `sections`.
fn published_registry_sections(
    name: &str,
    module: &[u8],
    authority: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    sections: &str,
) -> (TestRegistry, Vec<SigningKey>, PathBuf) {
    published_registry_trusting(
        name,
        module,
        authority,
        sections,
        &std::collections::BTreeSet::new(),
    )
}

/// [`published_registry_sections`] whose statement gives the trusted modules `trust`.
fn published_registry_trusting(
    name: &str,
    module: &[u8],
    authority: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    sections: &str,
    trust: &std::collections::BTreeSet<String>,
) -> (TestRegistry, Vec<SigningKey>, PathBuf) {
    let (mut registry, signing) = acme_with(40 * DAY);
    let inbox = scratch("ita-registry-inbox", name);
    let size = registry.entries.len() as u64;
    let checkpoint =
        String::from_utf8(registry.files[&format!("checkpoint/{size}")].clone()).unwrap();
    let note = una_project::tlog::note::parse_note(&checkpoint).unwrap();
    let root = una_project::tlog::note::parse_checkpoint(&note.text)
        .unwrap()
        .root;
    let memory = una_project::registry::bundle::Memory {
        source: "acme".to_owned(),
        files: registry.files.clone(),
    };
    let mut reader = Registry::open(
        "acme",
        &memory,
        &registry.pin(),
        &Point::At {
            size,
            hash: support::hash_hex(&root),
        },
        None,
    )
    .unwrap();
    let state = NameState::read(&mut reader, "acme/ledger").unwrap();
    let (text, files) = ledger_files_with("0.3.1", module, sections);
    let (manifest, errors) = una_syntax::ita::parse_manifest(&text);
    assert!(errors.is_empty(), "{errors:?}");
    let submission = submit::release(
        &manifest,
        files,
        authority,
        trust,
        &state,
        &signers(&signing),
    )
    .unwrap();
    // Published into a directory: the registry's inbox.
    submit::send(&Directory::new(&inbox), &submission).unwrap();
    log_submission(&mut registry, &inbox, &submission, "acme/ledger");
    registry.checkpoint(now() - 30 * DAY);
    registry.append("other", "filler");
    registry.checkpoint(now() - 60);
    (registry, signing, inbox)
}

// --- publish and yank ------------------------------------------------------------------------

fn published(target: &str) -> String {
    format!(
        "ita acme/demo\n  version 0.1.0\n  edition 0.4\n  about \"A demo\"\n  license \"Apache-2.0\"\n  publish to {target}\n"
    )
}

/// A fresh directory outside any git repository: below the system's temporary directory, which
/// the test checks holds no `.git` on its way to the root.
fn outside_git(name: &str) -> PathBuf {
    let base = std::fs::canonicalize(std::env::temp_dir())
        .unwrap()
        .join(format!("una-ita-registry-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    assert_eq!(
        una_project::registry::submit::git_entry(&base),
        Ok(None),
        "the temporary directory is inside a git repository"
    );
    base
}

/// A package `pkg` in a fresh directory outside any git repository.
fn package_outside_git(name: &str, manifest: &str) -> PathBuf {
    let dir = outside_git(name).join("pkg");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("ita.una"), manifest).unwrap();
    std::fs::write(dir.join("src/demo.una"), MODULE).unwrap();
    dir
}

#[test]
fn publish_refuses_what_rule_43_names_and_sends_nothing() {
    let store = scratch("ita-registry-store", "refusals");
    for (name, manifest, part) in [
        ("no-target", MANIFEST.to_owned(), "publish to"),
        (
            "path-need",
            format!(
                "{}\nneeds\n  util from path \"deps/util\"\n    accept name\n",
                published("acme")
            ),
            "path dependency",
        ),
    ] {
        let dir = package(&format!("publish-{name}"), &manifest);
        let (status, out, _) = una_in(&["una", "--json", "ita", "publish", path(&dir)], &store);
        assert_eq!(status, 1, "{name}");
        assert!(
            codes_of(&out).contains(&"U7013".to_owned()),
            "{name}: {out}"
        );
        assert!(out.contains(part), "{name}: {out}");
    }
    // A package that does not check is refused too.
    let dir = package_outside_git("unchecked", &published("itaty"));
    std::fs::write(
        dir.join("src/demo.una"),
        "module demo\n\npub one() -> Int = \"one\"\n",
    )
    .unwrap();
    let (status, out, _) = una_in(&["una", "--json", "ita", "publish", path(&dir)], &store);
    assert_eq!(status, 1);
    assert!(out.contains("checks at tier 1 with none"), "{out}");
}

/// Until the check for uncommitted changes is available, a package with a `.git` entry in its
/// directory or an ancestor is not published; no program is started to look.
#[test]
fn publish_refuses_a_package_in_a_git_repository() {
    let store = scratch("ita-registry-store", "git");
    let refused = |dir: &Path| {
        let (status, out, _) = una_in(&["una", "--json", "ita", "publish", path(dir)], &store);
        status == 1 && out.contains("uncommitted changes is not available yet")
    };
    // A package several directories below a repository's root. The test's target directory
    // may be anywhere, inside a checkout or not, so the repository is made here.
    let root = outside_git("in-repository");
    std::fs::create_dir(root.join(".git")).unwrap();
    let deep = root.join("a").join("b").join("pkg");
    std::fs::create_dir_all(deep.join("src")).unwrap();
    std::fs::write(deep.join("ita.una"), published("acme")).unwrap();
    std::fs::write(deep.join("src/demo.una"), MODULE).unwrap();
    assert!(refused(&deep), "a `.git` several directories above");
    let dir = package_outside_git("git-dir", &published("acme"));
    assert!(!refused(&dir));
    std::fs::create_dir(dir.join(".git")).unwrap();
    assert!(refused(&dir), "a `.git` directory");
    let dir = package_outside_git("git-file", &published("acme"));
    std::fs::write(dir.join(".git"), "gitdir: ../elsewhere\n").unwrap();
    assert!(refused(&dir), "a `.git` file");
    let dir = package_outside_git("git-above", &published("acme"));
    std::fs::create_dir(dir.parent().unwrap().join(".git")).unwrap();
    assert!(refused(&dir), "a `.git` in an ancestor");
}

/// A submission goes to the source the head names, at the URL it is declared with; an https
/// source has no transport yet, and nothing is sent.
#[test]
fn publish_and_yank_send_only_where_the_source_is_declared() {
    let store = scratch("ita-registry-store", "sources");
    let codes_and = |args: &[&str], part: &str| {
        let (status, out, _) = una_in(args, &store);
        assert_eq!(status, 1, "{out}");
        assert_eq!(codes_of(&out), ["U7013"], "{out}");
        assert!(out.contains(part), "{part}: {out}");
    };
    // `una check` of the package comes before the source is looked up (`spec/30 §15` rule 3),
    // and it needs the lock: each package is locked first, as a publisher does.
    let locked = |dir: &Path| {
        let (status, out, err) = una_in(&["una", "ita", "lock", path(dir)], &store);
        assert_eq!(status, 0, "{out}{err}");
    };
    let itaty = package_outside_git("itaty", &published("itaty"));
    locked(&itaty);
    codes_and(
        &["una", "--json", "ita", "publish", path(&itaty)],
        "no https transport yet",
    );
    codes_and(
        &["una", "--json", "ita", "yank", "0.1.0", path(&itaty)],
        "no https transport yet",
    );
    let lone = package_outside_git("lone", &published("acme"));
    locked(&lone);
    codes_and(
        &["una", "--json", "ita", "publish", path(&lone)],
        "declared by no",
    );
    let member = package_outside_git("member", &published("acme"));
    std::fs::write(
        member.parent().unwrap().join("itaty.una"),
        format!(
            "itaty\n  members\n    \"pkg\"\n\nsources\n  acme \"https://ita.acme.example\"\n    root \"sha256:{}\"\n    owners acme\n",
            "5e".repeat(32)
        ),
    )
    .unwrap();
    locked(&member);
    codes_and(
        &["una", "--json", "ita", "publish", path(&member)],
        "no https transport yet",
    );
    // A source the package's workspace does not declare is refused, and nothing is sent, the
    // name being well formed: `publish to` is checked against `itaty.una` when it is published.
    std::fs::write(member.join("ita.una"), published("other")).unwrap();
    codes_and(
        &["una", "--json", "ita", "publish", path(&member)],
        "`other` is not a source of",
    );
    codes_and(
        &["una", "--json", "ita", "yank", "0.1.0", path(&member)],
        "`other` is not a source of",
    );
    std::fs::write(member.join("ita.una"), published("acme")).unwrap();
    let (status, _, err) = una_in(&["una", "ita", "yank", "0.1", path(&member)], &store);
    assert_eq!(status, 2);
    assert!(err.contains("full version"), "{err}");
}

/// `una ita yank` reads an `ita.una` with `\r\n` line ends as the one with `\n`, and decodes
/// it once: a lone `\r` just before a `\r\n` is reported (U7008), at the `\r`, and nothing is
/// sent (#2252).
#[test]
fn yank_reads_crlf_line_ends_and_reports_a_lone_carriage_return() {
    let store = scratch("ita-registry-store", "yank-crlf");
    let dir = package_outside_git("yank-crlf", &published("itaty").replace('\n', "\r\n"));
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &store);
    assert_eq!(status, 0, "{out}{err}");
    let (status, out, _) = una_in(
        &["una", "--json", "ita", "yank", "0.1.0", path(&dir)],
        &store,
    );
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7013"], "{out}");
    assert!(out.contains("no https transport yet"), "{out}");
    let lone = published("itaty").replacen('\n', "\r\r\n", 1);
    std::fs::write(dir.join("ita.una"), &lone).unwrap();
    let (status, out, _) = una_in(
        &["una", "--json", "ita", "yank", "0.1.0", path(&dir)],
        &store,
    );
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7008"], "{out}");
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    let diagnostic = &document["diagnostics"][0];
    assert_eq!(
        diagnostic["message"],
        "carriage return not followed by a line feed"
    );
    assert_eq!(
        diagnostic["primary"]["start"],
        serde_json::json!({"line": 1, "col": 14}),
        "{out}"
    );
    assert_eq!(
        diagnostic["primary"]["end"],
        serde_json::json!({"line": 1, "col": 15}),
        "{out}"
    );
}

/// `una ita add` on an `ita.una` with `\r\n` line ends writes the same file as on the one
/// with `\n` alone: the text decoded once, `\n` line ends, and the new need (#2252).
#[test]
fn add_edits_an_ita_una_with_crlf_line_ends() {
    let (registry, _, _) = published_registry("add-crlf");
    let mut written = Vec::new();
    for (name, line_end) in [("add-lf", "\n"), ("add-crlf", "\r\n")] {
        let (dir, _, itaoca) = project(name, &registry);
        let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
        let (head, _) = manifest.split_once("\nneeds\n").unwrap();
        std::fs::write(
            dir.join("ita.una"),
            format!("{head}\n").replace('\n', line_end),
        )
        .unwrap();
        let output = std::process::Command::new(pinned_una::una_with_runtime())
            .current_dir(&dir)
            .args(["ita", "add", "acme/ledger", "0.3"])
            .env("UNA_ITAOCA", &itaoca)
            .output()
            .unwrap();
        assert!(output.status.success(), "{name}: {output:?}");
        written.push(std::fs::read_to_string(dir.join("ita.una")).unwrap());
    }
    assert!(!written[1].contains('\r'), "{:?}", written[1]);
    assert!(
        written[1].contains("\nneeds\n  acme/ledger 0.3"),
        "{}",
        written[1]
    );
    assert_eq!(written[1], written[0]);
}

// --- end to end: publish, lock and fetch through mirrors.una, yank, audit ------------------

/// A release published into a directory registry is locked and fetched through `mirrors.una`;
/// then its owner yanks it, and `una ita audit` reports U7014.
#[test]
fn a_published_release_is_locked_fetched_yanked_and_audited() {
    let (mut registry, signing, inbox) = published_registry("end-to-end");
    let (dir, mirror, itaoca) = project("end-to-end", &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let lock = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    assert!(lock.contains("package acme/ledger 0.3.1"), "{lock}");
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let (status, out, err) = una_in(&["una", "ita", "audit", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("audited 1 registry packages"), "{out}");
    // The owner yanks it: the yank is published into the directory and logged.
    let mut reader = client(&registry);
    let state = NameState::read(&mut reader, "acme/ledger").unwrap();
    drop(reader);
    let yank = submit::yank(
        &state,
        &Version::parse_full("0.3.1").unwrap(),
        &signers(&signing),
    )
    .unwrap();
    submit::send(&Directory::new(&inbox), &yank).unwrap();
    log_submission(&mut registry, &inbox, &yank, "acme/ledger");
    registry.checkpoint(now() - 30);
    registry.write(&mirror);
    let (status, out, _) = una_in(&["una", "--json", "ita", "audit", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7014"], "{out}");
    assert!(out.contains("0.3.1 is yanked"), "{out}");
    // A source no place can serve is not called clean: unavailable (U7013), since what is
    // missing never makes a verdict.
    std::fs::remove_file(itaoca.join("mirrors.una")).unwrap();
    let (status, out, _) = una_in(&["una", "--json", "ita", "audit", path(&dir)], &itaoca);
    assert_eq!(status, 1);
    assert_eq!(codes_of(&out), ["U7013"], "{out}");
    assert!(out.contains("audit reports nothing as clean"), "{out}");
}

/// `spec/30 §3` rule 1 (#2903): a path need and a registry need of one package on one major line
/// are U7008 at the second, in either order, by `una ita lock`, which writes nothing, and by
/// `una check`, which has no lock and no release to read.
#[test]
fn a_path_need_beside_a_registry_need_on_one_major_line_is_refused() {
    let (registry, _, _) = published_registry("path-and-registry");
    let release = "  acme/ledger 0.3 from acme\n";
    let local = "  acme/ledger as own from path \"deps/ledger\"\n    accept name\n";
    for (name, needs, origins) in [
        (
            "registry-then-path",
            format!("{release}{local}"),
            "from path \"deps/ledger\" and from source acme",
        ),
        (
            "path-then-registry",
            format!("{local}{release}"),
            "from source acme and from path \"deps/ledger\"",
        ),
    ] {
        let (dir, _, itaoca) = project(name, &registry);
        let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
        std::fs::write(dir.join("ita.una"), manifest.replace(release, &needs)).unwrap();
        std::fs::create_dir_all(dir.join("deps/ledger/src")).unwrap();
        std::fs::write(
            dir.join("deps/ledger/ita.una"),
            "ita acme/ledger\n  version 0.3.5\n  edition 0.4\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("deps/ledger/src/ledger.una"),
            "module ledger\n\npub total() -> Int = 4\n",
        )
        .unwrap();
        let expected = format!("`acme/ledger` is needed twice on the major line 0.3, {origins}");
        let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
        assert_eq!(status, 1, "{name}: {out}{err}");
        assert!(err.contains("U7008"), "{name}: {err}");
        assert!(err.contains(&expected), "{name}: {err}");
        assert!(!dir.join("ita.lock").exists(), "{name}");
        let (status, _, err) = una_in(&["una", "check", path(&dir)], &itaoca);
        assert_eq!(status, 1, "{name}: {err}");
        assert!(err.contains(&expected), "{name}: {err}");
    }
}

/// A registry `source` whose owner `acme` published each of `releases`, a name, a version and
/// the `needs` lines of its statement, a month ago.
fn registry_of(source: &str, releases: &[(&str, &str, &[&str])]) -> TestRegistry {
    let mut registry = TestRegistry::new(source);
    let key = keypair(60, "acme.laptop");
    registry.register("acme", &key);
    for (name, version, needs) in releases {
        let module = name.rsplit('/').next().unwrap();
        // A `needs` line of a statement is `<source> <name> <version>`.
        let mut manifest = format!("ita {name}\n  version {version}\n  edition 0.4\n");
        for (at, need) in needs.iter().enumerate() {
            let (from, need) = need.split_once(' ').unwrap();
            let section = if at == 0 { "\nneeds\n" } else { "" };
            manifest.push_str(&format!("{section}  {need} from {from}\n"));
        }
        registry.release_custom(
            name,
            version,
            &manifest,
            needs,
            "none",
            &format!("module {module}\n\npub one() -> Int = 1\n"),
            &[&key],
        );
    }
    registry.checkpoint(now() - 30 * DAY);
    registry.append("other", "filler");
    registry.checkpoint(now() - 60);
    registry
}

/// The code, the line and the message of each diagnostic of a `--json` document.
fn located_codes(out: &str) -> Vec<(String, u64, String)> {
    let document: serde_json::Value = serde_json::from_str(out).unwrap();
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["code"].as_str().unwrap().to_owned(),
                d["primary"]["start"]["line"].as_u64().unwrap(),
                d["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// The line of `text` that starts with `start`, from 1.
fn line_of(text: &str, start: &str) -> u64 {
    text.lines()
        .position(|line| line.starts_with(start))
        .unwrap() as u64
        + 1
}

/// `spec/30 §3` rule 1 (#2903): two needs of one package on one major line from two registries
/// are U7008 at the second, and `una ita lock` leaves the lock it finds as it was. On two major
/// lines, the lock holds both.
#[test]
fn two_registry_needs_of_one_package_on_one_major_line_are_refused() {
    let acme = registry_of(
        "acme",
        &[("acme/util", "0.3.1", &[]), ("acme/ledger", "0.3.1", &[])],
    );
    let other = registry_of(
        "other",
        &[("acme/util", "0.3.2", &[]), ("acme/util", "0.4.0", &[])],
    );
    let (dir, mirror, itaoca) = project("two-registries", &acme);
    let second = mirror.with_file_name("other");
    other.write(&second);
    std::fs::write(
        itaoca.join("mirrors.una"),
        format!(
            "mirrors\n  acme\n    \"file://{}\"\n  other\n    \"file://{}\"\n",
            mirror.display(),
            second.display()
        ),
    )
    .unwrap();
    // No source lists the owner, so a need of its packages may name either.
    let manifest = |needs: &str| {
        format!(
            "{MANIFEST}\nsources\n  acme \"https://ita.acme.example\"\n    root \"{}\"\n  other \"https://ita.other.example\"\n    root \"{}\"\n\nneeds\n{needs}",
            acme.pin(),
            other.pin()
        )
    };
    let first = "  acme/util 0.3 from acme\n";
    std::fs::write(dir.join("ita.una"), manifest(first)).unwrap();
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let before = std::fs::read(dir.join("ita.lock")).unwrap();
    let text = manifest(&format!("{first}  acme/util 0.3 as own from other\n"));
    std::fs::write(dir.join("ita.una"), &text).unwrap();
    let (status, out, err) = una_in(&["una", "--json", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}{err}");
    let expected = "`acme/util` is needed twice on the major line 0.3, from source other and from source acme; ita.lock holds a package once on its major line, so keep one of the needs";
    assert_eq!(
        located_codes(&out),
        [(
            "U7008".to_owned(),
            line_of(&text, "  acme/util 0.3 as own"),
            expected.to_owned()
        )]
    );
    assert_eq!(std::fs::read(dir.join("ita.lock")).unwrap(), before);
    let (status, _, err) = una_in(&["una", "check", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{err}");
    assert!(err.contains("U7008") && err.contains(expected), "{err}");
    // The accepted neighbor: `0.3` and `0.4` are two major lines.
    std::fs::write(
        dir.join("ita.una"),
        manifest(&format!("{first}  acme/util 0.4 as own from other\n")),
    )
    .unwrap();
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let lock = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    assert!(
        lock.contains("package acme/util 0.3.1\n") && lock.contains("package acme/util 0.4.0\n"),
        "{lock}"
    );
}

/// `spec/30 §10` rule 3 (#2903): a release whose own need brings in a package beside the root's
/// path need of it, on one major line, is U7013 at the need that reaches the release, for
/// different and for equal versions, and nothing is written. On two major lines, the lock holds
/// both.
#[test]
fn a_release_that_needs_a_package_the_root_takes_by_path_has_no_resolution() {
    let registry = registry_of(
        "acme",
        &[
            ("acme/util", "0.3.1", &[]),
            ("acme/ledger", "0.3.1", &["acme acme/util 0.3.1"]),
        ],
    );
    let (dir, _, itaoca) = project("beside-a-release", &registry);
    let release = "  acme/ledger 0.3 from acme\n";
    let local = "  acme/util from path \"deps/util\"\n    accept name\n";
    let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
    std::fs::create_dir_all(dir.join("deps/util/src")).unwrap();
    std::fs::write(
        dir.join("deps/util/src/util.una"),
        "module util\n\npub two() -> Int = 2\n",
    )
    .unwrap();
    let hold = |version: &str| {
        std::fs::write(
            dir.join("deps/util/ita.una"),
            format!("ita acme/util\n  version {version}\n  edition 0.4\n"),
        )
        .unwrap();
    };
    for (version, needs) in [
        ("0.3.0", format!("{local}{release}")),
        ("0.3.1", format!("{release}{local}")),
    ] {
        let text = manifest.replace(release, &needs);
        std::fs::write(dir.join("ita.una"), &text).unwrap();
        hold(version);
        let (status, out, err) = una_in(&["una", "--json", "ita", "lock", path(&dir)], &itaoca);
        assert_eq!(status, 1, "{version}: {out}{err}");
        assert_eq!(
            located_codes(&out),
            [(
                "U7013".to_owned(),
                line_of(&text, "  acme/ledger"),
                format!(
                    "`acme/ledger 0.3.1` needs `acme/util 0.3.1` from source acme, and ita.una needs `acme/util {version}` from path \"deps/util\", both on the major line 0.3; ita.lock holds a package once on its major line, so remove one of the needs of ita.una that bring them in, or take both from one source"
                )
            )]
        );
        assert!(!dir.join("ita.lock").exists(), "{version}");
    }
    // The accepted neighbor: the directory holds another major line.
    hold("0.4.0");
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let before = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    assert!(
        before.contains("package acme/util 0.3.1\n")
            && before.contains("package acme/util 0.4.0\n"),
        "{before}"
    );
    // A lock that is there stays as it was when the command refuses.
    hold("0.3.0");
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}{err}");
    assert!(err.contains("U7013"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("ita.lock")).unwrap(),
        before
    );
}

/// A locked and fetched release, then a log grown by one entry and a fresh checkpoint written
/// to the mirror, and `una ita lock` again: the lock's resolution point moves to the new size,
/// where Itaoca holds the files and no provenance yet. Returns the package, the mirror, Itaoca
/// and the new size.
fn relocked(name: &str) -> (PathBuf, PathBuf, PathBuf, u64) {
    let (mut registry, _, _) = published_registry(name);
    let (dir, mirror, itaoca) = project(name, &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("fetched acme/ledger 0.3.1"), "{out}");
    let before = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    registry.append("other", "filler after the lock");
    let size = registry.checkpoint(now() - 30);
    registry.write(&mirror);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let after = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    assert_ne!(before, after, "the point did not move");
    assert!(after.contains(&format!("checkpoint {size} ")), "{after}");
    (dir, mirror, itaoca, size)
}

/// The provenance a fetch stored of `acme/ledger 0.3.1` at the checkpoint of `size`.
fn ledger_provenance(itaoca: &Path, size: u64) -> PathBuf {
    itaoca
        .join("registry/acme/releases/acme+ledger-0.3.1")
        .join(format!("checkpoint-{size}-2.provenance"))
}

/// `spec/30 §14` rule 9 (#3013): after `una ita lock` moves the resolution point, Itaoca holds
/// the release's files but not its provenance at the new point, so the release is not held
/// with its provenance: `una ita fetch` fetches and stores the provenance at the new point, and
/// every command then loads the release.
#[test]
fn fetch_after_a_relock_stores_the_provenance_at_the_new_point() {
    let (dir, _, itaoca, size) = relocked("relock-fetch");
    assert!(!ledger_provenance(&itaoca, size).exists());
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("fetched acme/ledger 0.3.1"), "{out}");
    assert!(ledger_provenance(&itaoca, size).is_file());
    // Held with its provenance now.
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("acme/ledger 0.3.1 is in Itaoca"), "{out}");
    let (status, out, err) = una_in(&["una", "--json", "check", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
}

/// The must-reject twin of [`fetch_after_a_relock_stores_the_provenance_at_the_new_point`]:
/// Itaoca's files of the release were changed after the first fetch, so they do not verify
/// against the lock's digest. The fetch after the re-lock refuses them (U7010), as every load
/// does, and stores no provenance for them at the new point; the files are left as they are.
#[test]
fn fetch_after_a_relock_refuses_tampered_files_and_stores_nothing() {
    let (dir, _, itaoca, size) = relocked("relock-tampered");
    let packages = itaoca.join("packages/sha256");
    let held: Vec<_> = std::fs::read_dir(&packages).unwrap().collect();
    assert_eq!(held.len(), 1);
    let module = held[0].as_ref().unwrap().path().join("src/ledger.una");
    let mut permissions = std::fs::metadata(&module).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&module, permissions).unwrap();
    std::fs::write(&module, "module ledger\n\npub total() -> Int = 4\n").unwrap();
    let (status, out, _) = una_in(&["una", "--json", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7010"], "{out}");
    assert!(!out.contains("fetched acme/ledger"), "{out}");
    assert!(!ledger_provenance(&itaoca, size).exists());
    assert_eq!(
        std::fs::read_to_string(&module).unwrap(),
        "module ledger\n\npub total() -> Int = 4\n"
    );
    // Every load refuses it too.
    let (status, out, _) = una_in(&["una", "--json", "check", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7010"], "{out}");
}

/// The registry then logs an owner-chain entry it must not log, a revocation that leaves the
/// owner below the key floor (two keys at threshold 2), though the owner's threshold signs it:
/// the audit refuses the package (U7010) and reports, apart, the evidence against the registry
/// at the lock's `registry` section (U7010), naming that entry's log index, read from the
/// client's typed record.
#[test]
fn audit_reports_an_unacceptable_owner_chain_entry_as_evidence_against_the_registry() {
    let (mut registry, _, _) = published_registry("unacceptable");
    let (dir, mirror, itaoca) = project("unacceptable", &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let laptop = keypair(ACME_KEYS[0].0, ACME_KEYS[0].1);
    let desk = keypair(ACME_KEYS[1].0, ACME_KEYS[1].1);
    let below = registry.owner_event("acme", "revoke acme.spare", 2, &[&laptop, &desk]);
    registry.checkpoint(now() - 30);
    registry.write(&mirror);
    let (status, out, _) = una_in(&["una", "--json", "ita", "audit", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7010", "U7010"], "{out}");
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    let evidence: Vec<&serde_json::Value> = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| {
            d["message"]
                .as_str()
                .unwrap()
                .contains("evidence against the registry `acme`")
        })
        .collect();
    assert_eq!(evidence.len(), 1, "{out}");
    let message = evidence[0]["message"].as_str().unwrap();
    assert!(
        message.contains(&format!("it logged the entry {below} of the owner `acme`")),
        "{message}"
    );
}

/// A document that no place serves leaves the audit's state unavailable (U7013), told apart
/// from a copy that does not verify (U7010) by the client's record of omissions, never by a
/// message: here every map tile is gone from the only place that has a transport.
#[test]
fn audit_reports_an_omission_as_unavailable() {
    let (registry, _, _) = published_registry("omission");
    let (dir, mirror, itaoca) = project("omission", &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    std::fs::remove_dir_all(mirror.join("map")).unwrap();
    let (status, out, _) = una_in(&["una", "--json", "ita", "audit", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7013"], "{out}");
}

#[test]
fn audit_of_a_lock_with_no_registry_package_is_clean() {
    let store = scratch("ita-registry-store", "audit-plain");
    let plain = package("audit-plain", MANIFEST);
    una_in(&["una", "ita", "lock", path(&plain)], &store);
    let (status, out, _) = una_in(&["una", "ita", "audit", path(&plain)], &store);
    assert_eq!(status, 0, "{out}");
    assert!(out.contains("no registry package is locked"), "{out}");
}

#[test]
fn watch_reads_the_source_it_is_given() {
    let store = scratch("ita-registry-store", "watch");
    let (status, _, _) = una_in(&["una", "ita", "watch", "Acme"], &store);
    assert_eq!(status, 2);
    // The source must be declared where the command runs: here, nowhere.
    let (status, _, err) = una_in(&["una", "ita", "watch", "acme", "--from", "acme"], &store);
    assert_eq!(status, 2, "{err}");
}

// --- bundle and unbundle (rule 33) -----------------------------------------------------------

/// A locked, fetched package: its registry, the package, the mirror and Itaoca.
fn fetched(name: &str) -> (TestRegistry, PathBuf, PathBuf, PathBuf) {
    let (registry, _, _) = published_registry(name);
    let (dir, mirror, itaoca) = project(name, &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    (registry, dir, mirror, itaoca)
}

#[test]
fn a_bundle_carries_the_lock_to_an_air_gapped_itaoca() {
    let (registry, dir, _, itaoca) = fetched("bundle");
    let file = scratch("ita-registry-bundles", "one").join("demo.bundle");
    let (status, out, err) = una_in(&["una", "ita", "bundle", path(&file), path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("bundled 1 registry packages"), "{out}");
    // On another machine: a fresh Itaoca, with no mirror, filled from the bundle alone.
    let isolated = scratch("ita-registry-store", "bundle-isolated");
    let (status, out, err) = una_in(
        &["una", "ita", "unbundle", path(&file), path(&dir)],
        &isolated,
    );
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("stored acme/ledger 0.3.1 in Itaoca"), "{out}");
    // The floor is kept under the registry's identity, the hex SHA-256 of its pin
    // (`spec/30 §14` rule 3), never under the source's name.
    let id = una_project::itaoca::registry_id(&registry.pin());
    assert!(
        isolated
            .join("registry")
            .join(&id)
            .join("checkpoint")
            .exists(),
        "the floor is stored"
    );
    // Every copy matches the lock, and the package is still not verified until the registry
    // client supplies its key chain and name map proof: unavailable (`spec/30 §10` rule 11).
    let (status, out, _) = una_in(&["una", "--json", "ita", "verify", path(&dir)], &isolated);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7013"], "{out}");
    assert!(out.contains("match the lock"), "{out}");
    // Again: Itaoca holds it already.
    let (status, out, _) = una_in(
        &["una", "ita", "unbundle", path(&file), path(&dir)],
        &isolated,
    );
    assert_eq!(status, 0, "{out}");
}

/// A tampered bundle is refused (U7010) and leaves Itaoca as it was.
#[test]
fn a_tampered_bundle_is_refused() {
    let (_, dir, _, itaoca) = fetched("bundle-tampered");
    let file = scratch("ita-registry-bundles", "tampered").join("demo.bundle");
    let (status, _, _) = una_in(&["una", "ita", "bundle", path(&file), path(&dir)], &itaoca);
    assert_eq!(status, 0);
    let mut bytes = std::fs::read(&file).unwrap();
    // A byte of the module's text, inside the archive inside the bundle.
    let at = bytes
        .windows(b"pub total".len())
        .position(|w| w == b"pub total")
        .unwrap();
    bytes[at] = b'P';
    std::fs::write(&file, &bytes).unwrap();
    let isolated = scratch("ita-registry-store", "bundle-tampered-isolated");
    let (status, out, _) = una_in(
        &["una", "--json", "ita", "unbundle", path(&file), path(&dir)],
        &isolated,
    );
    assert_eq!(status, 1);
    assert_eq!(codes_of(&out), ["U7010"]);
    assert!(!isolated.join("packages").exists());
    assert!(!isolated.join("registry").exists());
}

/// ADR 0122, amendment of 2026-11-09 (L3): unbundling into an Itaoca whose root-version floor
/// holds the bundle's root version with another digest refuses the bundle as a fork of the root
/// chain (U7010) and writes no package; with the digest of the bundle's root it unbundles.
#[test]
fn unbundle_refuses_a_fork_at_the_root_version_floor() {
    let (registry, dir, _, itaoca) = fetched("bundle-root-fork");
    let file = scratch("ita-registry-bundles", "root-fork").join("demo.bundle");
    let (status, _, _) = una_in(&["una", "ita", "bundle", path(&file), path(&dir)], &itaoca);
    assert_eq!(status, 0);
    let id = una_project::itaoca::registry_id(&registry.pin());
    let floor = |store: &Path, text: &str| {
        let at = store.join("registry").join(&id);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("root-version"), text).unwrap();
    };
    let last = registry.roots.len();
    let digest = una_project::tlog::root::text_digest(registry.roots.last().unwrap()).unwrap();
    let isolated = scratch("ita-registry-store", "bundle-root-fork-isolated");
    floor(
        &isolated,
        &format!("{last} text sha256:{}\n", "0".repeat(64)),
    );
    let (status, out, err) = una_in(
        &["una", "--json", "ita", "unbundle", path(&file), path(&dir)],
        &isolated,
    );
    assert_eq!(status, 1, "{out}{err}");
    assert_eq!(codes_of(&out), ["U7010"], "{out}");
    assert!(out.contains("forked"), "{out}");
    assert!(!isolated.join("packages").exists());
    let same = scratch("ita-registry-store", "bundle-root-same-isolated");
    floor(&same, &format!("{last} text {digest}\n"));
    let (status, out, err) = una_in(&["una", "ita", "unbundle", path(&file), path(&dir)], &same);
    assert_eq!(status, 0, "{out}{err}");
}

/// Bundling reads the registry at the lock's resolution point: with no place to read it from,
/// nothing is written.
#[test]
fn bundle_needs_the_registry() {
    let (_, dir, _, itaoca) = fetched("bundle-no-place");
    std::fs::remove_file(itaoca.join("mirrors.una")).unwrap();
    let file = scratch("ita-registry-bundles", "no-place").join("demo.bundle");
    let (status, out, _) = una_in(
        &["una", "--json", "ita", "bundle", path(&file), path(&dir)],
        &itaoca,
    );
    assert_eq!(status, 1);
    assert_eq!(codes_of(&out), ["U7013"], "{out}");
    assert!(!file.exists());
}

// --- private sources (rule 42) ---------------------------------------------------------------

/// Runs the `una` binary in `dir`, as `una ita add` works on the package in the current
/// directory: the exit code, stdout and stderr.
fn una_at(dir: &Path, args: &[&str]) -> (u8, String, String) {
    let output = std::process::Command::new(pinned_una::una_with_runtime())
        .current_dir(dir)
        .args(args)
        .env_remove("UNA_ITAOCA")
        .output()
        .unwrap();
    (
        u8::try_from(output.status.code().unwrap()).unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// `una ita add` of an owner that a source of the root serves names that source itself, and
/// refuses another: a private owner's package never resolves at another registry.
#[test]
fn add_binds_an_owner_to_the_source_that_serves_it() {
    let manifest = format!(
        "{MANIFEST}\nsources\n  acme \"https://ita.acme.example\"\n    root \"sha256:{}\"\n    owners acme\n",
        "5e".repeat(32)
    );
    let dir = package("add-owner", &manifest);
    let (code, out, _) = una_at(&dir, &["--json", "ita", "add", "acme/ledger", "0.3"]);
    assert_eq!(code, 1);
    assert!(out.contains("`acme`"), "{out}");
    let (code, _, err) = una_at(
        &dir,
        &["ita", "add", "acme/ledger", "0.3", "--from", "itaty"],
    );
    assert_eq!(code, 2);
    assert!(err.contains("served by the source `acme`"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("ita.una")).unwrap(),
        manifest
    );
}

// --- review fixes: floors, symlinks and the environment --------------------------------------

/// Runs `una` with `variables` as the whole environment.
fn una_with(args: &[&str], variables: &[(&str, &str)]) -> (u8, String, String) {
    let variables: Vec<(String, String)> = variables
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let status = una_cli::run(
        args.iter().copied(),
        &mut stdout,
        &mut stderr,
        false,
        &|name| {
            Ok(variables
                .iter()
                .find(|(set, _)| set == name)
                .map(|(_, value)| value.clone()))
        },
        una_cli::Heap::unmeasured(),
    );
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

/// The audit proves that the fresh checkpoint extends the lock's resolution point, with no floor
/// stored: an empty Itaoca that holds only `mirrors.una`.
#[test]
fn audit_proves_the_lock_point_with_an_empty_itaoca() {
    let (_, dir, _, itaoca) = fetched("audit-lock-point");
    let empty = scratch("ita-registry-store", "audit-lock-point-empty");
    std::fs::copy(itaoca.join("mirrors.una"), empty.join("mirrors.una")).unwrap();
    let (status, out, err) = una_in(&["una", "ita", "audit", path(&dir)], &empty);
    assert_eq!(status, 0, "{out}{err}");
    // A lock whose resolution point the registry's log does not extend: not audited as clean.
    let lock = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    let at = lock.find("  checkpoint ").unwrap();
    let start = at + lock[at..].find("\"sha256:").unwrap() + 1;
    let forked = format!(
        "{}sha256:{}{}",
        &lock[..start],
        "00".repeat(32),
        &lock[start + 71..]
    );
    std::fs::write(dir.join("ita.lock"), forked).unwrap();
    let empty = scratch("ita-registry-store", "audit-lock-point-empty-2");
    std::fs::copy(itaoca.join("mirrors.una"), empty.join("mirrors.una")).unwrap();
    let (status, out, _) = una_in(&["una", "--json", "ita", "audit", path(&dir)], &empty);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7010"], "{out}");
}

/// A floor that cannot be stored is a note, never a failure (rule 39): with the registry's
/// floor directory read-only, the audit still verifies and succeeds, and says so.
#[cfg(unix)]
#[test]
fn a_floor_that_cannot_be_stored_is_a_note() {
    use std::os::unix::fs::PermissionsExt;
    let (registry, dir, _, itaoca) = fetched("floor-unstored");
    let floors = itaoca
        .join("registry")
        .join(una_project::itaoca::registry_id(&registry.pin()));
    std::fs::create_dir_all(&floors).unwrap();
    // Neither the lock file nor the directory can be written: no floor can be stored.
    let lock = floors.join("floor.lock");
    if lock.exists() {
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o444)).unwrap();
    }
    std::fs::set_permissions(&floors, std::fs::Permissions::from_mode(0o555)).unwrap();
    // A process that ignores file modes, as root does, can write here anyway: the test cannot
    // block the store this way, and says so.
    let probe = floors.join("probe");
    if std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok()
    {
        let _ = std::fs::remove_file(&probe);
        std::fs::set_permissions(&floors, std::fs::Permissions::from_mode(0o755)).unwrap();
        println!("skipped: running with privileges that ignore file modes");
        return;
    }
    let (status, out, err) = una_in(&["una", "ita", "audit", path(&dir)], &itaoca);
    std::fs::set_permissions(&floors, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(status, 0, "{out}{err}");
    assert!(out.contains("note: "), "{out}");
    assert!(out.contains("audited 1 registry packages"), "{out}");
}

/// A bundle reached through a symbolic link is refused, and nothing is written.
#[cfg(unix)]
#[test]
fn unbundle_follows_no_link() {
    let (_, dir, _, itaoca) = fetched("bundle-link");
    let base = scratch("ita-registry-bundles", "link");
    let file = base.join("demo.bundle");
    let (status, _, _) = una_in(&["una", "ita", "bundle", path(&file), path(&dir)], &itaoca);
    assert_eq!(status, 0);
    let link = base.join("link.bundle");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let isolated = scratch("ita-registry-store", "bundle-link-isolated");
    let (status, _, err) = una_in(
        &["una", "ita", "unbundle", path(&link), path(&dir)],
        &isolated,
    );
    assert_eq!(status, 2, "{err}");
    assert!(!isolated.join("packages").exists());
}

/// `GIT_DIR` or `GIT_WORK_TREE` set can put any directory in a repository: publish refuses.
#[test]
fn publish_refuses_with_git_variables_set() {
    let dir = package_outside_git("git-variables", &published("acme"));
    for variable in ["GIT_DIR", "GIT_WORK_TREE"] {
        let (status, out, _) = una_with(
            &["una", "--json", "ita", "publish", path(&dir)],
            &[(variable, "/elsewhere")],
        );
        assert_eq!(status, 1, "{variable}");
        assert!(out.contains(&format!("`{variable}` is set")), "{out}");
    }
}

/// A symbolic link to a large file is refused as a link, and the large file itself by its size
/// on the opened descriptor, before any of it is read.
#[cfg(unix)]
#[test]
fn unbundle_refuses_a_link_to_a_large_file() {
    let (_, dir, _, _) = fetched("bundle-large");
    let base = scratch("ita-registry-bundles", "large");
    let large = base.join("large.bundle");
    // Sparse: no disk is written for its length.
    std::fs::File::create(&large)
        .unwrap()
        .set_len(una_project::registry::bundle::MAX_BYTES + 1)
        .unwrap();
    let link = base.join("link.bundle");
    std::os::unix::fs::symlink(&large, &link).unwrap();
    let isolated = scratch("ita-registry-store", "bundle-large-isolated");
    for file in [&link, &large] {
        let (status, _, err) = una_in(
            &["una", "ita", "unbundle", path(file), path(&dir)],
            &isolated,
        );
        assert_eq!(status, 2, "{err}");
    }
    assert!(!isolated.join("packages").exists());
    let _ = std::fs::remove_file(&large);
}

// --- #2947: a `uses of` clause is part of a release statement's `authority` -----------------

/// `acme/ledger` with a public function that runs its caller's callback.
const LEDGER_OF: &[u8] =
    b"module ledger\n\npub each(action: fn(Int) -> Unit) -> Unit\n  uses of action\n=\n  action(1)\n  action(2)\n";

/// A statement this version writes always has the `of` key, so one whose code has a clause
/// it does not state, `of[]` or another clause, is refused at fetch (rule 37). A statement
/// with no `of` key predates the clauses and is fetched as it was (`tests/registry.rs`).
#[test]
fn a_statement_that_leaves_out_a_clause_of_its_code_is_refused() {
    let wrong = std::collections::BTreeMap::from([(
        "of".to_owned(),
        std::collections::BTreeSet::from(["ledger.walk.step".to_owned()]),
    )]);
    for (name, authority) in [
        ("of-empty", std::collections::BTreeMap::new()),
        ("of-wrong", wrong),
    ] {
        let (registry, _, _) = published_registry_with(name, LEDGER_OF, &authority);
        let (dir, _, itaoca) = project(name, &registry);
        let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
        assert_eq!(status, 0, "{name}: {out}{err}");
        let (status, out, err) = una_in(&["una", "--json", "ita", "fetch", path(&dir)], &itaoca);
        assert_eq!(status, 1, "{name}: {out}{err}");
        assert_eq!(codes_of(&out), ["U7010"], "{name}: {out}");
        assert!(out.contains("of[ledger.each.action]"), "{name}: {out}");
    }
}

/// A statement that states it is fetched, and the review lists the clause in the spec's form.
#[test]
fn a_statement_with_the_of_clause_of_its_code_is_fetched_and_reviewed() {
    let authority = std::collections::BTreeMap::from([(
        "of".to_owned(),
        std::collections::BTreeSet::from(["ledger.each.action".to_owned()]),
    )]);
    let (registry, _, _) = published_registry_with("of-stated", LEDGER_OF, &authority);
    let (dir, _, itaoca) = project("of-stated", &registry);
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    assert!(
        out.contains("; may nothing; uses of ledger.each.action\n"),
        "{out}"
    );
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
}

// --- #3212: a registry release's modules are held to its own budget of `checked` ---------------

/// A module of `acme/ledger` that uses `checked` once.
const LEDGER_CHECKED: &[u8] = b"module ledger\n\npub kind LedgerError = | Negative\n\npub natural(x: Int) -> Int\n  fails LedgerError\n=\n  checked(x, it >= 0) else fail Negative\n";

/// A registry release is a dependency like a path one (`spec/30 §12`, Owner decision 178 of
/// 2026-12-22): its module is held to the smaller of its own budget of `checked`, from the
/// `escapes` section of its `ita.una`, and the root's, and the report's `escapes.checked` shows
/// that budget. A release over its own budget never reaches the check, since `una ita lock`
/// checks its archive alone (U7010), so the refusal here is under a root whose budget is the
/// smaller one, and the message names the root's `ita.una`.
#[test]
fn a_registry_release_is_held_to_the_smaller_checked_budget() {
    for (name, root, own) in [
        ("checked-root-smaller-error", 0, 1),
        ("checked-root-smaller", 1, 3),
        ("checked-own-smaller", 3, 2),
    ] {
        let (registry, _, _) = published_registry_sections(
            name,
            LEDGER_CHECKED,
            &std::collections::BTreeMap::new(),
            &format!("\nescapes\n  checked per module {own}\n"),
        );
        let (dir, _, itaoca) = project(name, &registry);
        let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
        std::fs::write(
            dir.join("ita.una"),
            format!("{manifest}\nescapes\n  checked per module {root}\n"),
        )
        .unwrap();
        let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
        assert_eq!(status, 0, "{name}: {out}{err}");
        let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
        assert_eq!(status, 0, "{name}: {out}{err}");
        let (status, out, _) = una_in(&["una", "--json", "check", path(&dir)], &itaoca);
        if root == 0 {
            assert_eq!(status, 1, "{name}: {out}");
            assert_eq!(codes_of(&out), ["U7003"], "{name}: {out}");
            let document: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(
                document["diagnostics"][0]["message"],
                "module `ledger.ledger` uses `checked` 1 time, and `checked per module` in the `escapes` section of the root's `ita.una` allows 0",
                "{name}"
            );
            continue;
        }
        assert_eq!(status, 0, "{name}: {out}");
        let (status, out, err) = una_in(&["una", "--json", "report", path(&dir)], &itaoca);
        assert_eq!(status, 0, "{name}: {err}");
        let report: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            report["escapes"],
            serde_json::json!({ "checked": [
                { "module": "ledger.ledger", "count": 1, "budget": root.min(own) },
            ] }),
            "{name}"
        );
    }
}

// --- #2948: a registry release's trusted module is trusted only by the root's grant ------------

/// A module of `acme/ledger` that its release trusts: a policy that releases `secret` text.
const LEDGER_TRUSTED: &[u8] = b"trusted module ledger\n\npub policy reveal\n  from secret Text\n  to Text\n  via shown\n  purpose \"show a token\"\n  owner team\n\nshown(t: secret Text) -> Text = t\n";

/// `spec/30 §12` rule 2, `§13` rule 1 and `§14` rule 10 (#2948): a dependency's trusted module
/// is trusted only by the root's explicit grant, a trust line and the lock's consent. A registry
/// release with trusted modules is refused without that grant (U7012, by `una ita lock`), and in
/// this release it is not mounted even with it (U7008 at the need), so no route through a
/// registry trusts a dependency's module.
#[test]
fn a_registry_release_with_trusted_modules_is_never_trusted_without_the_roots_grant() {
    let trust = std::collections::BTreeSet::from(["ledger".to_owned()]);
    // No trust line: `una ita lock` refuses, with or without `--accept-trust`, and writes no lock.
    let (registry, _, _) = published_registry_trusting(
        "trusted-no-line",
        LEDGER_TRUSTED,
        &std::collections::BTreeMap::new(),
        "\ntrusted\n  ledger\n",
        &trust,
    );
    let (dir, _, itaoca) = project("trusted-no-line", &registry);
    let (status, out, err) = una_in(&["una", "--json", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}{err}");
    assert_eq!(codes_of(&out), ["U7012"], "{out}");
    assert!(
        out.contains("which no trust line of the root names"),
        "{out}"
    );
    assert!(!dir.join("ita.lock").exists());
    // A trust line for another major line, or for another source, is no grant either.
    let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
    // A second source, which serves another owner, for a trust line from another source.
    let other = manifest.replace(
        "    owners acme\n",
        &format!(
            "    owners acme\n  other \"https://ita.other.example\"\n    root \"sha256:{}\"\n    owners beta\n",
            "a".repeat(64)
        ),
    );
    for (manifest, line) in [
        (&manifest, "acme/ledger 1 from acme modules ledger"),
        (&other, "acme/ledger 0.3 from other modules ledger"),
    ] {
        std::fs::write(
            dir.join("ita.una"),
            format!("{manifest}\ntrust\n  {line}\n"),
        )
        .unwrap();
        let (status, out, err) = una_in(&["una", "--json", "ita", "lock", path(&dir)], &itaoca);
        assert_eq!(status, 1, "{line}: {out}{err}");
        assert!(
            codes_of(&out).contains(&"U7012".to_owned()),
            "{line}: {out}"
        );
        assert!(!dir.join("ita.lock").exists(), "{line}");
    }
    // The root's grant: the trust line and `--accept-trust` lock it, and this release still
    // does not mount it (U7008 at the need, `spec/30 §14` rule 10).
    std::fs::write(
        dir.join("ita.una"),
        format!("{manifest}\ntrust\n  acme/ledger 0.3 from acme modules ledger\n"),
    )
    .unwrap();
    let (status, out, err) = una_in(&["una", "ita", "lock", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}{err}");
    let at = format!("{out}{err}");
    let flag = at
        .rfind("--accept-trust acme/ledger@sha256:")
        .map(|start| {
            let rest = &at[start + "--accept-trust ".len()..];
            rest[..rest
                .find(|c: char| c.is_whitespace() || c == '`')
                .unwrap_or(rest.len())]
                .to_owned()
        })
        .unwrap_or_else(|| panic!("no --accept-trust flag: {at}"));
    let (status, out, err) = una_in(
        &["una", "ita", "lock", "--accept-trust", &flag, path(&dir)],
        &itaoca,
    );
    assert_eq!(status, 0, "{out}{err}");
    let lock = std::fs::read_to_string(dir.join("ita.lock")).unwrap();
    assert!(lock.contains("  trusted modules ledger\n"), "{lock}");
    let (status, out, err) = una_in(&["una", "ita", "fetch", path(&dir)], &itaoca);
    assert_eq!(status, 0, "{out}{err}");
    let (status, out, _) = una_in(&["una", "--json", "check", path(&dir)], &itaoca);
    assert_eq!(status, 1, "{out}");
    assert_eq!(codes_of(&out), ["U7008"], "{out}");
    assert!(
        out.contains(
            "has trusted modules, which this release does not load for a registry package yet"
        ),
        "{out}"
    );
}
