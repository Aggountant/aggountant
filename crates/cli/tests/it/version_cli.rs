//! `aggountant version`: the canon §10 drift contract, and `--version` as its
//! alias.

use std::process::{Command, Output};

use aggountant_ledger::{FISCAL_STORE_SCHEMA_VERSION, PII_STORE_SCHEMA_VERSION, SOFTWARE_VERSION};
use serde_json::Value;

/// Runs in an empty directory with a home path that does not exist, so a
/// command that looked for a company home would fail.
fn invoke(args: &[&str]) -> Output {
    let cwd = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args)
        .current_dir(cwd.path())
        .env("AGGOUNTANT_HOME", cwd.path().join("no-home-here"))
        .env_remove("AGGOUNTANT_BROKER_SCRIPT")
        .output()
        .expect("run aggountant")
}

fn json_of(output: &Output) -> Value {
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).expect("stdout is one JSON document")
}

#[test]
fn version_json_carries_the_drift_contract_without_a_home() {
    let value = json_of(&invoke(&["version", "--json"]));

    assert_eq!(value["schema_version"], 1);
    assert_eq!(value["supported_schemas"], serde_json::json!([1]));
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["software_version"], SOFTWARE_VERSION);
    match value["commit"].as_str() {
        Some(commit) => {
            assert_eq!(commit.len(), 40, "{commit}");
            assert!(commit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            assert!(SOFTWARE_VERSION.contains(commit));
            assert_eq!(value["build_provenance"]["kind"], "git");
            assert_eq!(
                value["dirty"],
                SOFTWARE_VERSION.ends_with("-dirty"),
                "{SOFTWARE_VERSION}"
            );
        }
        None => {
            assert!(value["commit"].is_null());
            assert_eq!(value["build_provenance"]["kind"], "tarball");
            assert_eq!(value["dirty"], false);
        }
    }
    assert!(value["build_provenance"]["note"].is_string());
    assert_eq!(
        value["store_schema_versions"]["fiscal"],
        FISCAL_STORE_SCHEMA_VERSION
    );
    assert_eq!(
        value["store_schema_versions"]["pii"],
        PII_STORE_SCHEMA_VERSION
    );

    let listed = json_of(&invoke(&["skill", "list", "--json"]));
    let names: Vec<&Value> = listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|skill| &skill["name"])
        .collect();
    let skills = value["skills"].as_array().unwrap();
    assert_eq!(value["skill_count"], skills.len());
    assert_eq!(
        skills
            .iter()
            .map(|skill| &skill["name"])
            .collect::<Vec<_>>(),
        names
    );
    for skill in skills {
        assert_eq!(skill["cli_version"], env!("CARGO_PKG_VERSION"));
        assert!(skill["schema_version"].is_u64());
    }
}

#[test]
fn version_text_is_human_readable() {
    let output = invoke(&["version"]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some(format!("aggountant {}", env!("CARGO_PKG_VERSION")).as_str())
    );
    assert!(lines.next().unwrap().starts_with("commit "));
    assert_eq!(
        lines.next(),
        Some(
            format!(
                "store schema: fiscal {FISCAL_STORE_SCHEMA_VERSION}, pii {PII_STORE_SCHEMA_VERSION}"
            )
            .as_str()
        )
    );
    assert!(lines.next().unwrap().ends_with(" bundled skills"));
    assert_eq!(lines.next(), None);
}

#[test]
fn version_flag_prints_the_same_bytes_as_the_subcommand() {
    for (alias, canonical) in [
        (&["--version"][..], &["version"][..]),
        (&["-V"][..], &["version"][..]),
        (&["--version", "--json"][..], &["version", "--json"][..]),
        (&["--json", "--version"][..], &["version", "--json"][..]),
    ] {
        let (alias_out, canonical_out) = (invoke(alias), invoke(canonical));
        assert_eq!(alias_out.status.code(), Some(0), "{alias:?}");
        assert_eq!(alias_out.status.code(), canonical_out.status.code());
        assert_eq!(alias_out.stdout, canonical_out.stdout, "{alias:?}");
        assert_eq!(alias_out.stderr, canonical_out.stderr, "{alias:?}");
    }
}
