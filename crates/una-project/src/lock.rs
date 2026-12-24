//! `verification.lock` (`spec/12 §9`, ADR 0021 rule 3).

use una_diag::Code;

use crate::document::{encoding_errors, integer, parse, string};
use crate::{Edition, ProjectError};

/// The solver version of the default lock: the version pinned by the repository's
/// `verification.lock`, which a test keeps in step.
pub const DEFAULT_SOLVER_VERSION: &str = "5.1.0";

/// The settings of `verification.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// `encoding_version`: `una-smt-1`, and `una-smt-2` in the lock of an edition `0.6`
    /// package ([`Edition::encoding`]).
    pub encoding_version: String,
    /// `solver`: always `z3` in v0.1.
    pub solver: String,
    /// `solver_version`: the exact solver version.
    pub solver_version: String,
    /// `logic`: always `QF_UFLIA` in v0.1.
    pub logic: String,
    /// `step_budget`: the solver's resource limit per query.
    pub step_budget: u64,
    /// `random_seed`: the solver's seed.
    pub random_seed: u64,
}

impl Default for Lock {
    /// The lock of a single file (ADR 0021 rule 3): the values of the repository's lock.
    fn default() -> Lock {
        Lock {
            encoding_version: "una-smt-1".to_owned(),
            solver: "z3".to_owned(),
            solver_version: DEFAULT_SOLVER_VERSION.to_owned(),
            logic: "QF_UFLIA".to_owned(),
            step_budget: 5_000_000,
            random_seed: 0,
        }
    }
}

impl Lock {
    /// The default lock of a package of `edition`: [`Lock::default`] with the edition's
    /// encoding.
    pub fn of(edition: Edition) -> Lock {
        Lock::default().with_encoding(edition)
    }

    /// This pin with the encoding of `edition`, whatever encoding it had: what `una ita lock`
    /// and `una migrate` write.
    pub fn with_encoding(self, edition: Edition) -> Lock {
        Lock {
            encoding_version: edition.encoding().to_owned(),
            ..self
        }
    }
}

/// The keys with a fixed value in v0.1.
const FIXED: [(&str, &str); 3] = [
    ("encoding_version", "una-smt-1"),
    ("solver", "z3"),
    ("logic", "QF_UFLIA"),
];

/// Parses `verification.lock` as read from disk, `file` decoded once (`spec/01 §1`):
/// [`parse_lock`] of its text, after the errors of its encoding. `verification.lock` is a TOML
/// document (`spec/12 §9`), which is valid UTF-8, so each ill-formed UTF-8 sequence, which
/// decoding replaced by U+FFFD and which TOML would otherwise read as that character in a
/// comment or a string such as `solver_version`, is U7004 at it, and so is a byte order mark at
/// the start of the file, as for `una.toml` (`spec/13 §7`, #2604, #2743). O(n) in the size of
/// the file.
pub fn parse_lock_file(file: &una_syntax::SourceFile) -> (Lock, Vec<ProjectError>) {
    let mut errors = encoding_errors(file, Code::U7004, "verification.lock");
    let (lock, parsed) = parse_lock(file.text());
    errors.extend(parsed);
    (lock, errors)
}

/// Parses `verification.lock`. exactly the six keys of `spec/12 §9`, with the
/// values v0.1 implements; every problem is U7004.
///
/// `text` must already be checked for its encoding, as [`parse_manifest`](crate::parse_manifest)
/// states for `una.toml`: every reader of a `verification.lock` on disk calls
/// [`parse_lock_file`] instead (#2743).
pub fn parse_lock(text: &str) -> (Lock, Vec<ProjectError>) {
    let mut lock = Lock::default();
    let mut errors = Vec::new();
    let Some(document) = parse(text, Code::U7004, &mut errors) else {
        return (lock, errors);
    };
    let mut seen = Vec::new();
    for (key, value) in document.get_ref().iter() {
        let name = key.get_ref().as_ref();
        seen.push(name.to_owned());
        if let Some((_, expected)) = FIXED.iter().find(|(fixed, _)| *fixed == name) {
            if let Some(found) = string(name, value, Code::U7004, &mut errors)
                && found.value != *expected
            {
                errors.push(ProjectError::new(
                    Code::U7004,
                    found.range,
                    format!(
                        "`{name}` must be \"{expected}\" in v0.1, not \"{}\"",
                        found.value
                    ),
                ));
            }
            continue;
        }
        match name {
            "solver_version" => {
                if let Some(version) = string(name, value, Code::U7004, &mut errors) {
                    if version.value.trim().is_empty() {
                        errors.push(ProjectError::new(
                            Code::U7004,
                            version.range,
                            "`solver_version` must not be empty",
                        ));
                    } else {
                        lock.solver_version = version.value;
                    }
                }
            }
            "step_budget" | "random_seed" => {
                let minimum = i128::from(name == "step_budget");
                let Some(number) = integer(name, value, Code::U7004, &mut errors) else {
                    continue;
                };
                match u64::try_from(number) {
                    Ok(number) if i128::from(number) >= minimum => {
                        if name == "step_budget" {
                            lock.step_budget = number;
                        } else {
                            lock.random_seed = number;
                        }
                    }
                    _ => errors.push(ProjectError::new(
                        Code::U7004,
                        value.span(),
                        format!("`{name}` must be {minimum} or more"),
                    )),
                }
            }
            other => errors.push(ProjectError::new(
                Code::U7004,
                key.span(),
                format!("unknown key `{other}` in verification.lock"),
            )),
        }
    }
    for required in [
        "encoding_version",
        "solver",
        "solver_version",
        "logic",
        "step_budget",
        "random_seed",
    ] {
        if !seen.iter().any(|name| name == required) {
            errors.push(ProjectError::new(
                Code::U7004,
                0..0,
                format!("verification.lock has no `{required}`"),
            ));
        }
    }
    (lock, errors)
}
