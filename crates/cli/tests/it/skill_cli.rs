//! Canon §15/§16 companion-skill discovery, installation, and pure printing.

use std::process::{Command, Output};

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args)
        .output()
        .expect("run aggountant")
}

#[test]
fn list_exposes_bundled_skill_metadata_in_text_and_json() {
    let text = invoke(&["skill", "list"]);
    assert_eq!(text.status.code(), Some(0));
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.starts_with("capture-receipt — "));

    let output = invoke(&["--json", "skill", "list"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["schema_version"], 1);
    assert_eq!(payload["skills"][0]["name"], "capture-receipt");
    assert_eq!(payload["skills"].as_array().unwrap().len(), 9);
    assert_eq!(payload["skills"][1]["name"], "aggountant-init");
    assert_eq!(payload["skills"][2]["name"], "vero-fi");
    assert_eq!(payload["skills"][3]["name"], "tulorekisteri");
    assert_eq!(payload["skills"][4]["name"], "e-services");
    assert_eq!(
        payload["skills"][4]["path_in_repo"],
        "skills/e-services/SKILL.md"
    );
    assert_eq!(payload["skills"][5]["name"], "close-year");
    assert_eq!(payload["skills"][6]["name"], "migrate");
    assert_eq!(
        payload["skills"][6]["files"],
        serde_json::json!([
            "SKILL.md",
            "kirjanpito.md",
            "alv.md",
            "tulorekisteri.md",
            "kululaskut.md",
            "briox.md",
            "holvi.md"
        ])
    );
    assert_eq!(
        payload["renamed"],
        serde_json::json!([{"name": "migrate-books", "renamed_to": "migrate"}])
    );
    assert_eq!(payload["skills"][7]["name"], "expense-claim");
    assert_eq!(
        payload["skills"][7]["requires"],
        serde_json::json!(["aggountant-init", "capture-receipt"])
    );
    assert_eq!(payload["skills"][8]["name"], "tuntipalkka");
    assert_eq!(
        payload["skills"][8]["requires"],
        serde_json::json!(["aggountant-init"])
    );
    assert_eq!(
        payload["skills"][0]["cli_version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(payload["skills"][0]["schema_version_skill"], 1);
}

#[test]
fn print_is_byte_identical_to_the_bundled_file_and_json_carries_metadata() {
    let expected = include_bytes!("../../../../skills/capture-receipt/SKILL.md");
    let output = invoke(&["skill", "print", "capture-receipt"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, expected);

    let output = invoke(&["skill", "print", "capture-receipt", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["schema_version"], 1);
    assert_eq!(payload["name"], "capture-receipt");
    assert_eq!(payload["cli_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(payload["schema_version_skill"], 1);
    assert_eq!(payload["path_in_repo"], "skills/capture-receipt/SKILL.md");
    assert_eq!(payload["content"].as_str().unwrap().as_bytes(), expected);
}

#[test]
fn install_supports_an_explicit_runtime_root_and_all_by_default() {
    let target = tempfile::tempdir().unwrap();
    let target_arg = target.path().to_str().unwrap();
    let output = invoke(&["--json", "skill", "install", "--target", target_arg]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["count"], 9);
    assert_eq!(payload["installed"][0]["action"], "created");

    let installed = target.path().join("capture-receipt").join("SKILL.md");
    assert_eq!(
        std::fs::read(installed).unwrap(),
        include_bytes!("../../../../skills/capture-receipt/SKILL.md")
    );
    assert_eq!(
        std::fs::read(target.path().join("vero-fi/SKILL.md")).unwrap(),
        include_bytes!("../../../../skills/vero-fi/SKILL.md")
    );
    assert_eq!(
        std::fs::read(target.path().join("tuntipalkka/SKILL.md")).unwrap(),
        include_bytes!("../../../../skills/tuntipalkka/SKILL.md")
    );
}

#[test]
fn install_defaults_to_claude_skill_home() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(["skill", "install", "capture-receipt", "--json"])
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(home
        .path()
        .join(".claude/skills/capture-receipt/SKILL.md")
        .is_file());
}

#[test]
fn unknown_skill_is_actionable_even_without_home() {
    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(["--json", "skill", "install", "not-a-skill"])
        .env_remove("HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let payload: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(payload["error_code"], "SKILL_NOT_FOUND");
    assert_eq!(payload["error_kind"], "user");
}

#[test]
fn successful_print_has_no_side_effects_in_the_agent_home() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(["skill", "print", "capture-receipt"])
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(!home.path().join(".claude").exists());
}

#[test]
fn reinstall_reports_unchanged_without_rewriting_content() {
    let target = tempfile::tempdir().unwrap();
    let target_arg = target.path().to_str().unwrap();
    assert_eq!(
        invoke(&["skill", "install", "--target", target_arg])
            .status
            .code(),
        Some(0)
    );
    let output = invoke(&[
        "--json",
        "skill",
        "install",
        "capture-receipt",
        "--target",
        target_arg,
    ]);
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["installed"][0]["action"], "unchanged");
}

#[test]
fn selected_capture_installs_its_shared_role_and_repairs_it_on_reinstall() {
    let target = tempfile::tempdir().unwrap();
    let args = [
        "--json",
        "skill",
        "install",
        "capture-receipt",
        "--target",
        target.path().to_str().unwrap(),
    ];
    let output = invoke(&args);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["count"], 2);
    let capture = target.path().join("capture-receipt");
    let text = std::fs::read_to_string(capture.join("SKILL.md")).unwrap();
    let role_link = text
        .split_once("[SOUL.md](")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0;
    let role = capture.join(role_link);
    assert_eq!(
        std::fs::read(&role).unwrap(),
        include_bytes!("../../../../skills/aggountant-init/SOUL.md")
    );
    assert_eq!(
        std::fs::read(target.path().join("aggountant-init/SKILL.md")).unwrap(),
        include_bytes!("../../../../skills/aggountant-init/SKILL.md")
    );

    std::fs::write(&role, "outdated role").unwrap();
    let repaired = invoke(&args);
    assert_eq!(repaired.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&repaired.stdout).unwrap();
    assert_eq!(payload["installed"][1]["action"], "updated");
    assert_eq!(
        std::fs::read(&role).unwrap(),
        include_bytes!("../../../../skills/aggountant-init/SOUL.md")
    );

    std::fs::remove_file(&role).unwrap();
    assert_eq!(invoke(&args).status.code(), Some(0));
    assert!(role.is_file());
    let output = invoke(&args);
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(payload["installed"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["action"] == "unchanged"));
}

const E_SERVICES: [(&str, &[u8]); 4] = [
    (
        "SKILL.md",
        include_bytes!("../../../../skills/e-services/SKILL.md"),
    ),
    (
        "omavero.md",
        include_bytes!("../../../../skills/e-services/omavero.md"),
    ),
    (
        "tulorekisteri.md",
        include_bytes!("../../../../skills/e-services/tulorekisteri.md"),
    ),
    (
        "selain.md",
        include_bytes!("../../../../skills/e-services/selain.md"),
    ),
];

#[test]
fn selected_vero_fi_installs_its_shared_role_and_e_services() {
    let target = tempfile::tempdir().unwrap();
    let args = [
        "--json",
        "skill",
        "install",
        "vero-fi",
        "--target",
        target.path().to_str().unwrap(),
    ];
    let output = invoke(&args);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["count"], 4);
    let names: Vec<_> = payload["installed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    // An install that knew `vero-fi` before the split still gets the Incomes
    // Register skill, and the VAT skill's own reference files.
    assert_eq!(
        names,
        ["vero-fi", "aggountant-init", "e-services", "tulorekisteri"]
    );
    for file in [
        "vero-fi/kayttoonotto.md",
        "vero-fi/hairiot.md",
        "tulorekisteri/SKILL.md",
        "tulorekisteri/kayttoonotto.md",
        "tulorekisteri/kiinnikurominen.md",
    ] {
        assert!(target.path().join(file).is_file(), "{file}");
    }
    assert_eq!(
        payload["installed"][2]["files"].as_array().unwrap().len(),
        E_SERVICES.len()
    );
    assert_eq!(
        std::fs::read(target.path().join("vero-fi/SKILL.md")).unwrap(),
        include_bytes!("../../../../skills/vero-fi/SKILL.md")
    );
    assert_eq!(
        std::fs::read(target.path().join("aggountant-init/SOUL.md")).unwrap(),
        include_bytes!("../../../../skills/aggountant-init/SOUL.md")
    );
    let e_services = target.path().join("e-services");
    for (file, expected) in E_SERVICES {
        assert_eq!(std::fs::read(e_services.join(file)).unwrap(), expected);
    }

    // A refresh rewrites a changed reference file and restores a missing one.
    std::fs::write(e_services.join("omavero.md"), "outdated entry").unwrap();
    std::fs::remove_file(e_services.join("selain.md")).unwrap();
    let output = invoke(&args);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let entry = &payload["installed"][2];
    assert_eq!(entry["name"], "e-services");
    assert_eq!(entry["action"], "created");
    let action = |name: &str| {
        entry["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["path"].as_str().unwrap().ends_with(name))
            .unwrap()["action"]
            .clone()
    };
    assert_eq!(action("SKILL.md"), "unchanged");
    assert_eq!(action("omavero.md"), "updated");
    assert_eq!(action("selain.md"), "created");
    for (file, expected) in E_SERVICES {
        assert_eq!(std::fs::read(e_services.join(file)).unwrap(), expected);
    }
}

#[test]
fn init_can_be_printed_and_installed_without_capture() {
    let output = invoke(&["skill", "print", "aggountant-init"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        output.stdout,
        include_bytes!("../../../../skills/aggountant-init/SKILL.md")
    );
    let target = tempfile::tempdir().unwrap();
    let output = invoke(&[
        "--json",
        "skill",
        "install",
        "aggountant-init",
        "--target",
        target.path().to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["count"], 1);
    assert_eq!(
        payload["installed"][0]["files"].as_array().unwrap().len(),
        5
    );
    for (file, expected) in [
        (
            "SOUL.md",
            include_bytes!("../../../../skills/aggountant-init/SOUL.md").as_slice(),
        ),
        (
            "avaavat-saldot.md",
            include_bytes!("../../../../skills/aggountant-init/avaavat-saldot.md").as_slice(),
        ),
        (
            "aineistopyynto.md",
            include_bytes!("../../../../skills/aggountant-init/aineistopyynto.md").as_slice(),
        ),
        (
            "tilikarttavaihdos.md",
            include_bytes!("../../../../skills/aggountant-init/tilikarttavaihdos.md").as_slice(),
        ),
    ] {
        assert_eq!(
            std::fs::read(target.path().join("aggountant-init").join(file)).unwrap(),
            expected,
            "{file}"
        );
    }
    assert!(!target.path().join("capture-receipt").exists());
}

#[test]
fn print_file_reaches_the_shared_role_through_the_link_a_skill_gives() {
    let soul: &[u8] = include_bytes!("../../../../skills/aggountant-init/SOUL.md");
    let output = invoke(&["skill", "print", "aggountant-init", "--file", "SOUL.md"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, soul);

    // The same relative link capture-receipt's text uses reaches the role.
    let output = invoke(&[
        "--json",
        "skill",
        "print",
        "capture-receipt",
        "--file",
        "../aggountant-init/SOUL.md",
    ]);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["name"], "capture-receipt");
    assert_eq!(payload["file"], "../aggountant-init/SOUL.md");
    assert_eq!(payload["path_in_repo"], "skills/aggountant-init/SOUL.md");
    assert_eq!(payload["content"].as_str().unwrap().as_bytes(), soul);

    let output = invoke(&[
        "skill",
        "print",
        "vero-fi",
        "--file",
        "../e-services/omavero.md",
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, E_SERVICES[1].1);
}

#[test]
fn print_file_refuses_a_file_the_install_does_not_write() {
    // aggountant-init requires nothing, so capture-receipt's files are not its.
    for (skill, file) in [
        ("aggountant-init", "../capture-receipt/SKILL.md"),
        ("capture-receipt", "SOUL.md"),
        (
            "capture-receipt",
            "../aggountant-init/../aggountant-init/SOUL.md",
        ),
    ] {
        let output = invoke(&["--json", "skill", "print", skill, "--file", file]);
        assert_eq!(output.status.code(), Some(1), "{skill} {file}");
        assert!(output.stdout.is_empty());
        let payload: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(payload["error_code"], "SKILL_FILE_NOT_FOUND");
        let message = payload["message"].as_str().unwrap();
        assert!(message.contains("available: SKILL.md"), "{message}");
    }
}

#[test]
fn list_json_names_each_skill_file_and_requirement() {
    let output = invoke(&["--json", "skill", "list"]);
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let init = &payload["skills"][1];
    assert_eq!(init["name"], "aggountant-init");
    assert_eq!(
        init["files"],
        serde_json::json!([
            "SKILL.md",
            "SOUL.md",
            "avaavat-saldot.md",
            "aineistopyynto.md",
            "tilikarttavaihdos.md"
        ])
    );
    assert_eq!(init["requires"], serde_json::json!([]));
    let vero = &payload["skills"][2];
    assert_eq!(
        vero["files"],
        serde_json::json!(["SKILL.md", "kayttoonotto.md", "hairiot.md"])
    );
    assert_eq!(
        vero["requires"],
        serde_json::json!(["aggountant-init", "e-services", "tulorekisteri"])
    );
}

#[test]
fn the_old_migrate_books_name_is_refused_with_its_new_name() {
    for args in [
        ["--json", "skill", "print", "migrate-books"],
        ["--json", "skill", "install", "migrate-books"],
    ] {
        let output = invoke(&args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(output.stdout.is_empty());
        let payload: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(payload["error_code"], "SKILL_RENAMED");
        assert_eq!(payload["error_kind"], "user");
        assert_eq!(payload["details"]["renamed_to"], "migrate");
        let message = payload["message"].as_str().unwrap();
        assert!(message.contains("skill install migrate"), "{message}");
    }
}

/// An earlier install left `migrate-books/` with the old text. Installing
/// never deletes, so its SKILL.md becomes a pointer to `migrate`; a target
/// that never had the old skill gets no such directory.
#[test]
fn installing_migrate_turns_an_old_migrate_books_install_into_a_pointer() {
    let fresh = tempfile::tempdir().unwrap();
    let output = invoke(&[
        "--json",
        "skill",
        "install",
        "--target",
        fresh.path().to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["renamed"], serde_json::json!([]));
    assert!(!fresh.path().join("migrate-books").exists());

    let target = tempfile::tempdir().unwrap();
    let old = target.path().join("migrate-books");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(
        old.join("SKILL.md"),
        "---\nname: migrate-books\n---\nold text\n",
    )
    .unwrap();
    std::fs::write(old.join("briox.md"), "old observations\n").unwrap();

    // Installing an unrelated skill leaves the old directory alone.
    let args = |name: &'static str| {
        [
            "--json",
            "skill",
            "install",
            name,
            "--target",
            target.path().to_str().unwrap(),
        ]
        .map(str::to_string)
    };
    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args("capture-receipt"))
        .output()
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["renamed"], serde_json::json!([]));

    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args("migrate"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let names: Vec<_> = payload["installed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "migrate",
            "aggountant-init",
            "vero-fi",
            "tulorekisteri",
            "e-services"
        ]
    );
    assert_eq!(payload["renamed"][0]["name"], "migrate-books");
    assert_eq!(payload["renamed"][0]["renamed_to"], "migrate");
    assert_eq!(payload["renamed"][0]["action"], "updated");
    let pointer = std::fs::read_to_string(old.join("SKILL.md")).unwrap();
    assert!(
        pointer.starts_with("---\nname: migrate-books\n"),
        "{pointer}"
    );
    let link = pointer
        .split_once("](")
        .unwrap()
        .1
        .split_once(')')
        .unwrap()
        .0;
    assert_eq!(
        std::fs::read(old.join(link)).unwrap(),
        include_bytes!("../../../../skills/migrate/SKILL.md")
    );
    // Nothing is deleted: the stale reference file stays, unlinked.
    assert!(old.join("briox.md").is_file());

    let output = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(args("migrate"))
        .output()
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(payload["renamed"][0]["action"], "unchanged");

    let text = Command::new(env!("CARGO_BIN_EXE_aggountant"))
        .args(["skill", "install", "migrate", "--target"])
        .arg(target.path())
        .output()
        .unwrap();
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("now points to migrate"), "{text}");
}
