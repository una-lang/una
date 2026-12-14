//! The build stamp (#2694; ADR 0139, amendment of 2026-12-13, rule 2; `docs/release-gates.md`
//! §4): the channel, the date and the commit of a candidate of the daily train, given at build
//! time in `UNA_BUILD_STAMP`, so that `main` gets no daily commit and the version of `Cargo.toml`
//! stays that of the last stable release.
//!
//! The form is `<channel>.<YYYYMMDD>.<sha>`: a channel of [`CHANNELS`], the date of the cut in
//! UTC (a real calendar date, four, two and two digits), and the full 40-digit lowercase
//! hexadecimal commit, as `candidate.20261214.0123...`. `scripts/build-stamp.sh` applies the same
//! rules for the scripts, and a test holds the two to the same cases.
//!
//! The channel `nightly` is refused: the form `0.N.k-nightly.YYYYMMDD` is reserved, and no build
//! carries it until the Owner decides on a nightly channel under #2695 (ADR 0139's amendment of
//! 2026-12-13, item 4; Owner decision 49).
//!
//! A stamp changes only the build record (ADR 0124 rule 20), which gains the key `stamp`; a build
//! without one has no such key, so its record, and the solver handshake that hashes it, are those
//! of a build before #2694, and `una --version` is the same in both (`spec/13 §5`: it names no
//! commit).
//!
//! This file is compiled twice: into `una-cli`, and into its build script (`build.rs`, by
//! `#[path]`), which checks the stamp and writes it for the crate. It uses `std` alone.

/// The channels a stamp may name: `candidate`, the daily cut of `main`, and `stable`, the cut of
/// Friday that a stable release may come from (`docs/release-gates.md` §4).
#[allow(dead_code)] // read by `parse`, which the build script and the tests use
pub(crate) const CHANNELS: [&str; 2] = ["candidate", "stable"];

/// A checked build stamp: its three fields, borrowed from the text it was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BuildStamp<'a> {
    /// One of [`CHANNELS`].
    pub(crate) channel: &'a str,
    /// The date of the cut, `YYYYMMDD`, in UTC.
    pub(crate) date: &'a str,
    /// The full commit the candidate was cut from, 40 lowercase hexadecimal digits.
    pub(crate) sha: &'a str,
}

/// Reads and checks a stamp of the form `<channel>.<YYYYMMDD>.<sha>`; the error names the field
/// at fault and the form. O(n) in the length of `text`.
// Used by the build script, which writes the stamp, and by the tests; the crate reads only the
// stamp the build script wrote.
#[allow(dead_code)]
pub(crate) fn parse(text: &str) -> Result<BuildStamp<'_>, String> {
    const FORM: &str =
        "the form is <channel>.<YYYYMMDD>.<sha>, as candidate.20261214.<40 hex digits>";
    let fields: Vec<&str> = text.split('.').collect();
    let &[channel, date, sha] = fields.as_slice() else {
        return Err(format!(
            "UNA_BUILD_STAMP {text:?} has {} fields, not 3: {FORM}",
            fields.len()
        ));
    };
    if channel == "nightly" {
        return Err("UNA_BUILD_STAMP names the channel nightly, which no build carries until the Owner decides on a nightly channel (#2695, ADR 0139 amendment of 2026-12-13)".to_owned());
    }
    if !CHANNELS.contains(&channel) {
        return Err(format!(
            "UNA_BUILD_STAMP names the channel {channel:?}, not one of {}: {FORM}",
            CHANNELS.join(", ")
        ));
    }
    if !calendar_date(date) {
        return Err(format!(
            "UNA_BUILD_STAMP has the date {date:?}, not a calendar date YYYYMMDD: {FORM}"
        ));
    }
    if sha.len() != 40
        || !sha
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!(
            "UNA_BUILD_STAMP has the commit {sha:?}, not 40 lowercase hexadecimal digits: {FORM}"
        ));
    }
    Ok(BuildStamp { channel, date, sha })
}

/// Whether `date` is eight digits `YYYYMMDD` that name a day of the Gregorian calendar, from year
/// 2000 (no candidate is older).
#[allow(dead_code)]
fn calendar_date(date: &str) -> bool {
    if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let number = |range: std::ops::Range<usize>| {
        date.get(range)
            .and_then(|digits| digits.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let (year, month, day) = (number(0..4), number(4..6), number(6..8));
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 2000 && (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::{BuildStamp, parse};
    use std::process::Command;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    /// The cases both checkers are held to: the stamp, and whether it is accepted.
    fn cases() -> Vec<(String, bool)> {
        let stamp = |channel: &str, date: &str, sha: &str| format!("{channel}.{date}.{sha}");
        vec![
            (stamp("candidate", "20261214", SHA), true),
            (stamp("stable", "20261218", SHA), true),
            (stamp("candidate", "20240229", SHA), true),
            (stamp("candidate", "20000229", SHA), true),
            (stamp("candidate", "20261231", SHA), true),
            (stamp("nightly", "20261214", SHA), false),
            (stamp("release", "20261214", SHA), false),
            (stamp("Candidate", "20261214", SHA), false),
            (stamp("", "20261214", SHA), false),
            (stamp("candidate", "20260229", SHA), false),
            (stamp("candidate", "21000229", SHA), false),
            (stamp("candidate", "20261301", SHA), false),
            (stamp("candidate", "20261200", SHA), false),
            (stamp("candidate", "20261131", SHA), false),
            (stamp("candidate", "19991231", SHA), false),
            (stamp("candidate", "2026-12-14", SHA), false),
            (stamp("candidate", "2026121", SHA), false),
            (stamp("candidate", "+2026121", SHA), false),
            (stamp("candidate", "20261214", &SHA.to_uppercase()), false),
            (stamp("candidate", "20261214", &SHA[..39]), false),
            (stamp("candidate", "20261214", &format!("{SHA}0")), false),
            (format!("candidate.20261214.{SHA}.extra"), false),
            (format!("candidate.20261214.{SHA}\n"), false),
            (format!(" candidate.20261214.{SHA}"), false),
            ("candidate".to_owned(), false),
            (String::new(), false),
        ]
    }

    #[test]
    fn a_stamp_reads_as_its_three_fields() {
        let text = format!("candidate.20261214.{SHA}");
        assert_eq!(
            parse(&text),
            Ok(BuildStamp {
                channel: "candidate",
                date: "20261214",
                sha: SHA,
            })
        );
    }

    #[test]
    fn a_stamp_is_accepted_only_in_its_form() {
        for (text, accepted) in cases() {
            assert_eq!(
                parse(&text).is_ok(),
                accepted,
                "{text:?}: {:?}",
                parse(&text)
            );
        }
    }

    #[test]
    fn the_nightly_channel_is_refused_with_its_reason() {
        let error = parse(&format!("nightly.20261214.{SHA}")).unwrap_err();
        assert!(error.contains("#2695"), "{error}");
    }

    /// `scripts/build-stamp.sh check` accepts exactly the stamps this parser accepts, so the
    /// scripts that pass a stamp and the build that embeds it never disagree.
    #[test]
    fn the_script_checks_the_same_cases() {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/build-stamp.sh");
        for (text, accepted) in cases() {
            let output = Command::new("bash")
                .args([script, "check", &text])
                .output()
                .unwrap();
            assert_eq!(
                output.status.success(),
                accepted,
                "{text:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
