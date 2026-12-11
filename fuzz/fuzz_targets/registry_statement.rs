//! The `registry_statement` fuzz target: the reader of a release statement (ADR 0122 rule 37,
//! `spec/30 §11` rule 6) and the check of rule 26 between two statements, on any text. Reading
//! never panics; a statement that reads names a package, `name` or `owner/name` (ADR 0122 rules
//! 6 and 44, #2676), as each of its needs does, each need at a full version written canonically,
//! at a source name that `publish to` could write (#2733), none of these names with a last
//! segment that is reserved or has the skeleton of a reserved name (ADR 0122 rule 45, #2742),
//! and is within its own authority and trust.
#![no_main]

use libfuzzer_sys::fuzz_target;
use una_project::ita::{check_package_name, check_source_name};
use una_project::names::reserved_like;
use una_project::tlog::release::{parse_statement, within};
use una_project::version::Version;
use una_syntax::ita::PkgName;

fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(statement) = parse_statement(&text) {
        let package = |name: &str| match name.split_once('/') {
            Some((owner, short)) => PkgName {
                owner: Some(owner.to_owned()),
                name: short.to_owned(),
            },
            None => PkgName {
                owner: None,
                name: name.to_owned(),
            },
        };
        assert!(check_package_name(&package(&statement.name)).is_ok());
        assert!(reserved_like(&package(&statement.name).name).is_none());
        assert!(check_source_name(&statement.source).is_ok());
        for (_, need, version) in &statement.needs {
            assert!(check_package_name(&package(need)).is_ok());
            assert!(reserved_like(&package(need).name).is_none());
            assert_eq!(Version::parse_full(&version.to_string()).as_ref(), Ok(version));
        }
        assert!(within(&statement, &statement).is_ok());
        assert!(statement.needs.iter().all(|(source, _, _)| *source == statement.source));
    }
});
