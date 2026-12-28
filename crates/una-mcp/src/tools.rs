//! The tool table `una-mcp/1` (ADR 0150 rules 1.3 to 1.5, 1.9 and 4.2): the tools, their input
//! and output schemas, and the check of a call's arguments.

use serde_json::{Value, json};
use una_diag::text::quoted;

use crate::root::{MAX_QUOTED, check_text};

/// The version of the tool table: the tools, their names and their input schemas (rule 4.2).
pub const TOOLS_VERSION: &str = "una-mcp/1";

/// The schema of the document of a refusal (rule 1.4).
pub const REFUSAL_SCHEMA: &str = "una.mcp-refusal/1";

/// A tool call whose arguments are those of its tool. A `path` has passed the check of its text,
/// and the server checks where it leads before the command runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// `una --json check <path> --tier <tier>`.
    Check {
        /// The package directory or file, relative to the root.
        path: String,
        /// The tier of the check.
        tier: Tier,
    },
    /// `una --json fix <path> --tier <tier>`, with `--dry-run` unless `write`.
    Fix {
        /// The package directory or file, relative to the root.
        path: String,
        /// The tier of the final check.
        tier: Tier,
        /// Whether files are written.
        write: bool,
    },
    /// `una --json fmt <path>`, with `--check` unless `write`.
    Fmt {
        /// The package directory or file, relative to the root.
        path: String,
        /// Whether files are written.
        write: bool,
    },
    /// `una --json explain <code>`.
    Explain {
        /// The diagnostic code.
        code: String,
    },
    /// `una --json --version`.
    Version,
}

/// The tier of a check (`spec/12 §1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Every check except proof obligations.
    Zero,
    /// Tier 0 and every proof obligation.
    One,
}

impl Call {
    /// The path the call names, for a tool that takes one.
    pub fn path(&self) -> Option<&str> {
        match self {
            Call::Check { path, .. } | Call::Fix { path, .. } | Call::Fmt { path, .. } => {
                Some(path)
            }
            Call::Explain { .. } | Call::Version => None,
        }
    }

    /// The call of the tool `name` with `arguments`, `None` when the request has none. An
    /// unknown tool, an unknown key, a value of another type or outside its set, a missing `code`
    /// and a path whose text is refused (rule 2.2) are errors, whose text names the rule.
    pub(crate) fn parse(name: &str, arguments: Option<&Value>) -> Result<Call, String> {
        let none = serde_json::Map::new();
        let arguments = match arguments {
            None => &none,
            Some(Value::Object(arguments)) => arguments,
            Some(_) => return Err("the `arguments` of a call are an object".to_owned()),
        };
        let keys: &[&str] = match name {
            "check" => &["path", "tier"],
            "fix" => &["path", "tier", "write"],
            "fmt" => &["path", "write"],
            "explain" => &["code"],
            "version" => &[],
            _ => return Err(format!("unknown tool `{}`", quoted(name, MAX_QUOTED))),
        };
        if let Some(unknown) = arguments.keys().find(|key| !keys.contains(&key.as_str())) {
            return Err(format!(
                "the tool `{name}` takes no argument `{}`",
                quoted(unknown, MAX_QUOTED)
            ));
        }
        let path = || match arguments.get("path") {
            None => Ok(".".to_owned()),
            Some(Value::String(path)) => check_text(path).map(|()| path.clone()),
            Some(_) => Err("the argument `path` is a string".to_owned()),
        };
        let tier = || match arguments.get("tier") {
            None => Ok(Tier::One),
            Some(tier) => match tier.as_u64() {
                Some(0) => Ok(Tier::Zero),
                Some(1) => Ok(Tier::One),
                _ => Err("the argument `tier` is 0 or 1".to_owned()),
            },
        };
        let write = || match arguments.get("write") {
            None => Ok(false),
            Some(Value::Bool(write)) => Ok(*write),
            Some(_) => Err("the argument `write` is true or false".to_owned()),
        };
        match name {
            "check" => Ok(Call::Check {
                path: path()?,
                tier: tier()?,
            }),
            "fix" => Ok(Call::Fix {
                path: path()?,
                tier: tier()?,
                write: write()?,
            }),
            "fmt" => Ok(Call::Fmt {
                path: path()?,
                write: write()?,
            }),
            "explain" => match arguments.get("code") {
                Some(Value::String(code)) => Ok(Call::Explain { code: code.clone() }),
                Some(_) => Err("the argument `code` is a string".to_owned()),
                None => Err("the tool `explain` needs the argument `code`".to_owned()),
            },
            _ => Ok(Call::Version),
        }
    }
}

/// One tool of the table: its input schema's properties, the required ones, the schema of its
/// document, and whether it only reads.
fn tool(
    name: &str,
    description: &str,
    properties: &Value,
    required: &[&str],
    document: &str,
    read_only: bool,
) -> Value {
    let mut input = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });
    if let Value::Object(input) = &mut input
        && !required.is_empty()
    {
        input.insert("required".to_owned(), json!(required));
    }
    // Hints to the host (rule 1.9): the server's own checks are the guarantee.
    let annotations = if read_only {
        json!({ "readOnlyHint": true })
    } else {
        json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true })
    };
    json!({
        "name": name,
        "description": description,
        "inputSchema": input,
        "outputSchema": {
            "type": "object",
            "properties": { "schema": { "enum": [document, REFUSAL_SCHEMA] } },
            "required": ["schema"],
        },
        "annotations": annotations,
    })
}

/// The tools of `una-mcp/1`, in a fixed order. Every text is a fixed string of the release: no
/// text of the project ever enters it (rule 5.2).
pub(crate) fn table() -> Value {
    let path = json!({
        "type": "string",
        "default": ".",
        "description": "The package directory, or a single file, relative to the server's root",
    });
    let tier = json!({
        "type": "integer",
        "enum": [0, 1],
        "default": 1,
        "description": "0 runs every check but the proofs; 1 also proves every obligation",
    });
    let write = json!({
        "type": "boolean",
        "default": false,
        "description": "Write the files; false reports what would change and writes none",
    });
    json!([
        tool(
            "check",
            "Check a Una package or file: syntax, types, effects, capabilities, information flow and, at tier 1, every proof obligation. Returns the document of `una --json check`.",
            &json!({ "path": path, "tier": tier }),
            &[],
            "una.diagnostics/1",
            true,
        ),
        tool(
            "fix",
            "Apply the mechanical repairs that a check reports, then format. Never applies a repair that widens authority or visibility. Returns the document of `una --json fix`.",
            &json!({ "path": path, "tier": tier, "write": write }),
            &[],
            "una.fix/1",
            false,
        ),
        tool(
            "fmt",
            "Put the modules of a Una package or file in canonical form, or report where they differ from it. Returns the document of `una --json fmt`.",
            &json!({ "path": path, "write": write }),
            &[],
            "una.diagnostics/1",
            false,
        ),
        tool(
            "explain",
            "Explain a diagnostic code of Una, with examples and how to fix it. Returns the document of `una --json explain`.",
            &json!({
                "code": { "type": "string", "description": "A diagnostic code, for example U0001" },
            }),
            &["code"],
            "una.explain/1",
            true,
        ),
        tool(
            "version",
            "The version of `una`, the editions it serves and its solver. Returns the document of `una --json --version`.",
            &json!({}),
            &[],
            "una.version/1",
            true,
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_root_tier_1_and_no_write() {
        let check = Call::Check {
            path: ".".to_owned(),
            tier: Tier::One,
        };
        assert_eq!(Call::parse("check", None), Ok(check.clone()));
        assert_eq!(Call::parse("check", Some(&json!({}))), Ok(check));
        assert_eq!(
            Call::parse("fix", None),
            Ok(Call::Fix {
                path: ".".to_owned(),
                tier: Tier::One,
                write: false,
            })
        );
        assert_eq!(
            Call::parse("fmt", Some(&json!({ "path": "src/a.una", "write": true }))),
            Ok(Call::Fmt {
                path: "src/a.una".to_owned(),
                write: true,
            })
        );
        assert_eq!(Call::parse("version", None), Ok(Call::Version));
    }

    #[test]
    fn arguments_outside_the_input_schema_are_refused() {
        for (name, arguments) in [
            ("check", json!({ "tier": 2 })),
            ("check", json!({ "tier": -1 })),
            ("check", json!({ "tier": 1.0 })),
            ("check", json!({ "tier": "1" })),
            ("check", json!({ "tier": null })),
            ("check", json!({ "path": 1 })),
            ("check", json!({ "path": null })),
            ("check", json!({ "path": "../x" })),
            ("check", json!({ "write": true })),
            ("check", json!({ "timings": "x" })),
            ("check", json!({ "solver_wallclock": 1 })),
            ("check", json!([])),
            ("check", json!(null)),
            ("fix", json!({ "write": "yes" })),
            ("fix", json!({ "write": 1 })),
            ("fmt", json!({ "write": null })),
            ("fmt", json!({ "tier": 1 })),
            ("explain", json!({})),
            ("explain", json!({ "code": 1 })),
            ("version", json!({ "path": "." })),
            ("run", json!({})),
            ("test", json!({})),
            ("build", json!({})),
            ("Check", json!({})),
        ] {
            assert!(
                Call::parse(name, Some(&arguments)).is_err(),
                "{name} {arguments}"
            );
        }
        // `arguments: null` is not an absent key.
        assert!(Call::parse("version", Some(&Value::Null)).is_err());
    }

    #[test]
    fn the_table_holds_five_tools_with_closed_inputs() {
        let table = table();
        let tools = table.as_array().unwrap();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, ["check", "fix", "fmt", "explain", "version"]);
        for tool in tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], json!(false));
            assert_eq!(tool["outputSchema"]["required"], json!(["schema"]));
            assert_eq!(
                tool["outputSchema"]["properties"]["schema"]["enum"][1],
                REFUSAL_SCHEMA
            );
            let writes = matches!(tool["name"].as_str(), Some("fix" | "fmt"));
            assert_eq!(tool["annotations"]["readOnlyHint"], json!(!writes));
            // The schema and the parser agree on every key.
            for key in tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
            {
                let name = tool["name"].as_str().unwrap();
                let error = Call::parse(name, Some(&json!({ key.as_str(): [] }))).unwrap_err();
                assert!(!error.contains("takes no argument"), "{name}: {error}");
            }
        }
    }
}
