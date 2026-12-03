//! `aggountant version`: the drift contract of the AI-first CLI canon (§10).
//! It tells an agent or release tooling which build it is talking to: the
//! package version, the commit the binary was built from, the JSON contract
//! version, the store schema versions the binary expects and the bundled
//! skills. It reads no company home.

use serde_json::{json, Value};

use aggountant_ledger::{FISCAL_STORE_SCHEMA_VERSION, PII_STORE_SCHEMA_VERSION, SOFTWARE_VERSION};

/// The `schema_version` every `--json` payload of this binary carries.
const JSON_SCHEMA_VERSION: u32 = 1;

pub(crate) fn execute() -> Value {
    let build = Build::parse(SOFTWARE_VERSION);
    let skills = crate::skill::versions();
    json!({
        "schema_version": JSON_SCHEMA_VERSION,
        "version": env!("CARGO_PKG_VERSION"),
        "commit": build.commit,
        "dirty": build.dirty,
        "build_provenance": build.provenance(),
        "software_version": SOFTWARE_VERSION,
        "supported_schemas": [JSON_SCHEMA_VERSION],
        "store_schema_versions": {
            "fiscal": FISCAL_STORE_SCHEMA_VERSION,
            "pii": PII_STORE_SCHEMA_VERSION,
        },
        "skill_count": skills.len(),
        "skills": skills,
    })
}

pub(crate) fn human(value: &Value) -> String {
    let commit = match value["commit"].as_str() {
        Some(sha) if value["dirty"] == true => format!("{sha} (with uncommitted changes)"),
        Some(sha) => sha.to_string(),
        None => "unknown (built without git metadata)".to_string(),
    };
    format!(
        "aggountant {}\ncommit {commit}\nstore schema: fiscal {}, pii {}\nJSON schema {}, {} bundled skills",
        value["version"].as_str().unwrap_or("?"),
        value["store_schema_versions"]["fiscal"],
        value["store_schema_versions"]["pii"],
        value["schema_version"],
        value["skill_count"],
    )
}

/// Rewrites a leading `--version` (or `-V`), also right after a leading
/// `--json`, into the `version` subcommand, so both spellings print the same
/// bytes (canon §10). A later `--version` belongs to the subcommand's parser.
pub(crate) fn alias_version_flag(mut args: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let first = if args.get(1).is_some_and(|arg| arg == "--json") {
        2
    } else {
        1
    };
    if args
        .get(first)
        .is_some_and(|arg| arg == "--version" || arg == "-V")
    {
        args[first] = "version".into();
    }
    args
}

/// What the build script's `git describe --always --dirty --long --abbrev=40`
/// says about the source the binary was built from.
#[derive(Debug, PartialEq, Eq)]
struct Build {
    /// The full 40-hex commit, or `None` when the build had no git metadata.
    commit: Option<String>,
    dirty: bool,
}

impl Build {
    fn parse(describe: &str) -> Build {
        let (rest, dirty) = match describe.strip_suffix("-dirty") {
            Some(rest) => (rest, true),
            None => (describe, false),
        };
        // `<tag>-<n>-g<sha>` after a tag, a bare `<sha>` in a history without one.
        let last = rest.rsplit('-').next().unwrap_or(rest);
        let sha = if last.len() == 41 {
            last.strip_prefix('g')
        } else {
            Some(last)
        };
        match sha.filter(|sha| is_full_sha(sha)) {
            Some(sha) => Build {
                commit: Some(sha.to_string()),
                dirty,
            },
            None => Build {
                commit: None,
                dirty: false,
            },
        }
    }

    fn provenance(&self) -> Value {
        match self.commit {
            Some(_) => json!({"kind": "git", "note": "commit stamped from git at build time"}),
            None => {
                json!({"kind": "tarball", "note": "no git metadata in the source the binary was built from"})
            }
        }
    }
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::{alias_version_flag, Build};

    const SHA: &str = "70a73d606a837b573395a678e703573c0d6a95bd";

    #[test]
    fn describe_after_a_tag_yields_the_full_commit() {
        assert_eq!(
            Build::parse(&format!("v0.3.0-76-g{SHA}")),
            Build {
                commit: Some(SHA.into()),
                dirty: false
            }
        );
    }

    #[test]
    fn describe_without_a_tag_and_dirty_is_recognised() {
        assert_eq!(
            Build::parse(&format!("{SHA}-dirty")),
            Build {
                commit: Some(SHA.into()),
                dirty: true
            }
        );
        assert_eq!(
            Build::parse(&format!("release-candidate-0-g{SHA}-dirty")).commit,
            Some(SHA.into())
        );
    }

    #[test]
    fn a_build_without_git_has_no_commit() {
        for describe in ["unknown-no-git", "v0.3.0", "", "g1234"] {
            assert_eq!(
                Build::parse(describe),
                Build {
                    commit: None,
                    dirty: false
                },
                "{describe}"
            );
        }
    }

    #[test]
    fn version_flag_is_aliased_only_in_leading_position() {
        let alias = |args: &[&str]| {
            alias_version_flag(args.iter().map(Into::into).collect())
                .into_iter()
                .map(|arg| arg.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(alias(&["a", "--version"]), ["a", "version"]);
        assert_eq!(alias(&["a", "-V", "--json"]), ["a", "version", "--json"]);
        assert_eq!(
            alias(&["a", "--json", "--version"]),
            ["a", "--json", "version"]
        );
        assert_eq!(
            alias(&["a", "chart", "--version"]),
            ["a", "chart", "--version"]
        );
        assert_eq!(alias(&["a", "--", "--version"]), ["a", "--", "--version"]);
    }
}
