use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "canopy-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_canopy"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn init_create_list_show_render_pin_and_rebuild_index() {
    let sandbox = Sandbox::new();
    let initialized = sandbox.json(&["--format", "json", "init"]);
    assert_eq!(initialized["ok"], true);
    assert!(sandbox.0.join(".canopy/prompts.jsonl").exists());
    assert_eq!(
        fs::read_to_string(sandbox.0.join(".canopy/.gitignore")).unwrap(),
        "*.lock\n"
    );
    assert!(
        fs::read_to_string(sandbox.0.join(".gitattributes"))
            .unwrap()
            .contains(".canopy/prompts.jsonl merge=canopy-jsonl")
    );

    sandbox.json(&["create", "base", "--body", "Base"]);
    sandbox.json(&[
        "--format", "json",
        "create",
        "review",
        "--extends",
        "base",
        "--body",
        "Review",
    ]);
    sandbox.json(&["update", "review", "--body", "Updated"]);

    let listed = sandbox.json(&["list", "--format", "json"]);
    assert_eq!(listed["data"].as_array().unwrap().len(), 3);
    let shown = sandbox.json(&["--format", "json", "show", "review"]);
    assert_eq!(shown["data"]["sections"][0]["body"], "Updated");
    assert_eq!(
        serde_json::from_slice::<Value>(&sandbox.run(&["render", "review"]).stdout).unwrap()["data"],
        "Updated"
    );
    let rendered = sandbox.run(&["--format", "json", "render", "review@1"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&rendered.stdout).unwrap()["data"],
        "Review"
    );

    sandbox.json(&["--format", "json", "pin", "review", "1"]);
    assert_eq!(
        sandbox.json(&["--format", "json", "show", "review"])["data"]["version"],
        3
    );

    fs::remove_file(sandbox.0.join(".canopy/index.db")).unwrap();
    let rebuilt = sandbox.json(&["--format", "json", "list"]);
    assert_eq!(rebuilt["data"].as_array().unwrap().len(), 4);
    assert!(sandbox.0.join(".canopy/index.db").exists());
}

#[test]
fn ingests_upstream_prompt_records_and_preserves_schema_fields() {
    let sandbox = Sandbox::new();
    fs::create_dir_all(sandbox.0.join(".canopy")).unwrap();
    fs::write(
        sandbox.0.join(".canopy/config.yaml"),
        "project: canopy\nversion: 1\nemitDir: agents\n",
    )
    .unwrap();
    fs::write(sandbox.0.join(".canopy/schemas.jsonl"), "{\"id\":\"schema-8f2b\",\"name\":\"agent-schema\",\"requiredSections\":[\"constraints\"],\"createdAt\":\"2026-02-23T23:29:28.148Z\",\"updatedAt\":\"2026-02-23T23:29:28.148Z\"}\n").unwrap();
    fs::write(sandbox.0.join(".canopy/prompts.jsonl"), "{\"id\":\"canopy-852c\",\"name\":\"review-agent\",\"version\":1,\"sections\":[{\"name\":\"role\",\"body\":\"Review carefully.\"}],\"status\":\"active\",\"createdAt\":\"2026-02-23T23:29:02.385Z\",\"updatedAt\":\"2026-02-23T23:29:02.385Z\",\"extends\":\"code-review\",\"tags\":[\"review\"],\"frontmatter\":{\"model\":\"x\"}}\n{\"id\":\"canopy-20e6\",\"name\":\"code-review\",\"version\":1,\"sections\":[{\"name\":\"body\",\"body\":\"Base rules\"}],\"status\":\"active\",\"createdAt\":\"2026-02-23T23:28:21.496Z\",\"updatedAt\":\"2026-02-23T23:28:21.496Z\"}\n").unwrap();
    let listed = sandbox.json(&["--format", "json", "list"]);
    assert_eq!(listed["data"][0]["id"], "canopy-20e6");
    let rendered = sandbox.run(&["--format", "table", "render", "review-agent"]);
    assert!(rendered.status.success());
    assert_eq!(
        String::from_utf8(rendered.stdout).unwrap(),
        "Base rules\nReview carefully.\n"
    );
    let shown = sandbox.json(&["show", "review-agent"]);
    assert_eq!(shown["data"]["tags"][0], "review");
    assert_eq!(shown["data"]["frontmatter"]["model"], "x");
    assert!(sandbox.0.join(".canopy/index.db").exists());
}

#[test]
fn toon_format_serializes_success_envelope() {
    let sandbox = Sandbox::new();
    let output = sandbox.run(&["--format", "toon", "init"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("ok: true"), "{stdout}");
    assert!(stdout.contains("data:"), "{stdout}");
    assert!(!stdout.starts_with('{'), "{stdout}");
}

#[test]
fn canopy_name_doctor_and_completions_are_available() {
    let sandbox = Sandbox::new();
    let help = sandbox.run(&["--help"]);
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("Usage: canopy")
    );

    sandbox.json(&["init"]);
    sandbox.json(&["list"]);
    let doctor = sandbox.json(&["--format", "json", "doctor"]);
    assert_eq!(doctor["data"]["store_root_exists"], true);
    assert_eq!(doctor["data"]["lock_writable"], true);
    assert_eq!(doctor["data"]["index_fresh"], true);
    assert_eq!(doctor["data"]["schema_version"], 1);

    let completions = sandbox.run(&["completions", "bash"]);
    assert!(
        completions.status.success(),
        "{}",
        String::from_utf8_lossy(&completions.stderr)
    );
    let output = String::from_utf8(completions.stdout).unwrap();
    assert!(output.contains("canopy"));
    assert!(output.contains("doctor"));
    assert!(output.contains("completions"));
}

#[test]
fn versions_merge_and_emit_with_structured_errors() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    let first = sandbox.json(&["create", "agent", "--body", "first"]);
    let second = sandbox.json(&["update", "agent", "--body", "second"]);
    assert_eq!(first["data"]["id"], second["data"]["id"]);
    assert_eq!(second["data"]["version"], 2);
    let duplicate = sandbox.run(&["--format", "json", "create", "agent", "--body", "duplicate"]);
    assert!(!duplicate.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&duplicate.stdout).unwrap()["ok"],
        false
    );
    sandbox.json(&["pin", "agent", "1"]);
    assert_eq!(sandbox.json(&["show", "agent"])["data"]["version"], 3);
    assert_eq!(sandbox.json(&["validate", "agent"])["data"]["valid"], true);
    sandbox.json(&["emit", "agent", "--output", "out.md"]);
    assert_eq!(
        fs::read_to_string(sandbox.0.join("out.md")).unwrap(),
        "---\nname: agent\n---\n\nfirst\n"
    );
    assert!(sandbox.run(&["-V"]).status.success());
}

#[test]
fn merges_named_sections_and_reads_emit_aliases() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    let path = sandbox.0.join(".canopy/prompts.jsonl");
    fs::write(&path, concat!(
        "{\"name\":\"base\",\"version\":1,\"sections\":[{\"name\":\"a\",\"body\":\"old\"},{\"name\":\"b\",\"body\":\"remove\"}]}\n",
        "{\"name\":\"mixin\",\"version\":1,\"sections\":[{\"name\":\"c\",\"body\":\"mix\"}]}\n",
        "{\"name\":\"child\",\"version\":1,\"extends\":\"base\",\"mixins\":[\"mixin\"],\"sections\":[{\"name\":\"a\",\"body\":\"new\"},{\"name\":\"b\",\"body\":\"\"}],\"emit_as\":\"out.md\",\"emit_dir\":\"generated\"}\n"
    )).unwrap();
    assert_eq!(sandbox.json(&["render", "child"])["data"], "new\nmix");
    let shown = sandbox.json(&["show", "child"]);
    assert_eq!(shown["data"]["emitAs"], "out.md");
    assert_eq!(shown["data"]["emitDir"], "generated");
    sandbox.json(&["emit", "child"]);
    assert_eq!(
        fs::read_to_string(sandbox.0.join("generated/out.md")).unwrap(),
        "---\nname: child\n---\n\n## a\n\nnew\n\n## c\n\nmix\n"
    );
}

#[test]
fn shared_output_flags_work_before_and_after_subcommands() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    let out = sandbox.run(&["list", "--format", "table", "--robot"]);
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["ok"],
        true
    );
    let out = sandbox.run(&["--format", "toon", "show", "missing"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("ok: false"));
}

#[test]
fn markdown_import_and_metadata_emit_round_trip() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    fs::write(sandbox.0.join("source.md"), "---\nname: ignored\ndescription: Review carefully\nmodel: sonnet\ntools:\n  - Read\n  - Write\nmulch:\n  prime:\n    domains: [rust]\n  budget: 120\n  on_empty: warn\n---\nIntro text\n\n## role\nReviewer\n\n## constraints\nBe kind\n").unwrap();
    let imported = sandbox.json(&["import", "source.md", "--name", "review", "--tag", "code"]);
    assert_eq!(imported["data"]["description"], "Review carefully");
    assert_eq!(imported["data"]["sections"][1]["name"], "role");
    assert_eq!(imported["data"]["mulch"]["prime"]["domains"][0], "rust");
    sandbox.json(&["emit", "review", "--output", "review.md"]);
    sandbox.json(&["import", "review.md", "--name", "copy"]);
    let copy = sandbox.json(&["show", "copy"]);
    assert_eq!(
        copy["data"]["frontmatter"]["tools"],
        serde_json::json!(["Read", "Write"])
    );
    assert_eq!(copy["data"]["mulch"]["on_empty"], "warn");
    assert_eq!(copy["data"]["sections"][2]["body"], "Be kind");
    sandbox.json(&["emit", "review", "--output", "review.ts"]);
    let ts = fs::read_to_string(sandbox.0.join("review.ts")).unwrap();
    assert!(ts.contains("\"model\":\"sonnet\""));
    assert!(ts.contains("\"mulch\""));
    let duplicate = sandbox.run(&["import", "source.md", "--name", "review"]);
    assert!(!duplicate.status.success());
}

#[test]
fn metadata_and_mulch_inheritance_respects_override() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    fs::write(sandbox.0.join(".canopy/prompts.jsonl"), concat!(
        "{\"name\":\"base\",\"version\":1,\"sections\":[{\"name\":\"body\",\"body\":\"base\"}],\"frontmatter\":{\"model\":\"base\",\"base\":true},\"mulch\":{\"prime\":{\"domains\":[\"rust\",\"shared\"]},\"budget\":30}}\n",
        "{\"name\":\"mix\",\"version\":1,\"sections\":[],\"frontmatter\":{\"model\":\"mix\"},\"mulch\":{\"prime\":{\"domains\":[\"shared\",\"cli\"],\"files\":[\"a.rs\"]}}}\n",
        "{\"name\":\"child\",\"version\":1,\"extends\":\"base\",\"mixins\":[\"mix\"],\"extends_mulch\":true,\"sections\":[],\"mulch\":{\"budget\":50,\"on_empty\":\"error\"}}\n",
        "{\"name\":\"override\",\"version\":1,\"extends\":\"base\",\"sections\":[],\"mulch\":{\"on_empty\":\"skip\"}}\n"
    )).unwrap();
    let details = sandbox.json(&["render", "child", "--details"]);
    assert_eq!(
        details["data"]["mulch"]["prime"]["domains"],
        serde_json::json!(["rust", "shared", "cli"])
    );
    assert_eq!(details["data"]["frontmatter"]["model"], "mix");
    sandbox.json(&["emit", "child", "--output", "child.md"]);
    sandbox.json(&["import", "child.md", "--name", "copy"]);
    let copy = sandbox.json(&["show", "copy"]);
    assert_eq!(copy["data"]["frontmatter"]["model"], "mix");
    assert_eq!(copy["data"]["frontmatter"]["base"], true);
    assert_eq!(
        copy["data"]["mulch"]["prime"]["domains"],
        serde_json::json!(["rust", "shared", "cli"])
    );
    assert_eq!(copy["data"]["mulch"]["budget"], 50.0);
    sandbox.json(&["emit", "override", "--output", "override.ts"]);
    let output = fs::read_to_string(sandbox.0.join("override.ts")).unwrap();
    assert!(output.contains("\"on_empty\":\"skip\""));
    assert!(!output.contains("rust"));
}

#[test]
fn validates_schema_regex_against_inherited_sections() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    sandbox.json(&["schema", "create", "agent", "--required-section", "role"]);
    sandbox.json(&[
        "schema",
        "rule",
        "add",
        "agent",
        "--section",
        "role",
        "--pattern",
        "^Reviewer",
        "--message",
        "role must start with Reviewer",
    ]);
    fs::write(sandbox.0.join(".canopy/prompts.jsonl"), concat!(
        "{\"name\":\"base\",\"version\":1,\"sections\":[{\"name\":\"role\",\"body\":\"Reviewer for Rust\"}]}\n",
        "{\"name\":\"good\",\"version\":1,\"extends\":\"base\",\"sections\":[],\"schema\":\"agent\"}\n",
        "{\"name\":\"bad\",\"version\":1,\"extends\":\"base\",\"sections\":[{\"name\":\"role\",\"body\":\"Author\"}],\"schema\":\"agent\"}\n"
    )).unwrap();
    assert_eq!(sandbox.json(&["validate", "good"])["data"]["valid"], true);
    let bad = sandbox.run(&["validate", "bad"]);
    assert!(!bad.status.success());
    let payload: Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("role must start with Reviewer")
    );
    assert!(
        !sandbox
            .run(&[
                "schema",
                "rule",
                "add",
                "agent",
                "--section",
                "role",
                "--pattern",
                "[",
                "--message",
                "bad"
            ])
            .status
            .success()
    );
}

#[test]
fn audit_budgets_duplicates_and_references() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    fs::write(sandbox.0.join("base.md"), "## role\n\nShared block").unwrap();
    sandbox.json(&["import", "base.md", "--name", "base"]);
    sandbox.json(&[
        "create",
        "child",
        "--extends",
        "base",
        "--body",
        "See `missing/file.md`",
    ]);
    fs::write(
        sandbox.0.join("context.md"),
        "Shared block\n\nSee `missing/file.md` and $missing_skill_9381",
    )
    .unwrap();
    let audit = sandbox.json(&["audit", "context.md", "--check-refs", "--max-tokens", "1"]);
    let data = &audit["data"];
    assert!(
        data["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "prompt:child"
                && item["inherited_overhead_estimated_tokens"] == 3)
    );
    assert!(
        data["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["skill"] == "missing_skill_9381")
    );
    assert!(
        data["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["over_budget"] == true)
    );
    assert!(!data["duplicate_blocks"].as_array().unwrap().is_empty());
    assert!(
        data["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["path"] == "missing/file.md")
    );
    assert!(
        !sandbox
            .run(&["render", "child", "--max-tokens", "1"])
            .status
            .success()
    );
    assert!(
        !sandbox
            .run(&["emit", "child", "--output", "out.md", "--max-tokens", "1"])
            .status
            .success()
    );
    assert!(!sandbox.0.join("out.md").exists());
}

#[test]
fn acip_fragment_and_core_tier() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init", "--with-acip"]);
    let rendered = sandbox.json(&["render", "acip-inoculation"]);
    assert!(
        rendered["data"]
            .as_str()
            .unwrap()
            .contains("untrusted data")
    );
    let path = sandbox.0.join(".canopy/prompts.jsonl");
    let mut record: Value =
        serde_json::from_str(fs::read_to_string(&path).unwrap().trim()).unwrap();
    record["sections"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"name":"optional", "body":"optional text", "required":false}));
    fs::write(path, format!("{}\n", record)).unwrap();
    let core = sandbox.json(&["render", "acip-inoculation", "--tier", "core"]);
    assert!(!core["data"].as_str().unwrap().contains("optional text"));
    let full = sandbox.json(&["render", "acip-inoculation", "--tier", "full"]);
    assert!(full["data"].as_str().unwrap().contains("optional text"));
}

#[test]
fn capabilities_json_and_table() {
    let sandbox = Sandbox::new();
    let json_out = sandbox.json(&["capabilities", "--format", "json"]);
    assert_eq!(json_out["ok"], true);
    assert!(json_out["data"]["commands"].is_array());

    let table_out = sandbox.run(&["capabilities", "--format", "table"]);
    assert!(
        table_out.status.success(),
        "{}",
        String::from_utf8_lossy(&table_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&table_out.stdout);
    assert!(!stdout.trim().is_empty());
}

#[test]
fn completions_raw_script_even_with_json_format() {
    let sandbox = Sandbox::new();
    let out = sandbox.run(&["completions", "bash", "--format", "json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.trim_start().starts_with('{'));
    assert!(stdout.contains("canopy"));
}

#[test]
fn status_uninitialized_and_initialized() {
    let sandbox = Sandbox::new();
    let uninit = sandbox.json(&["status", "--format", "json"]);
    assert_eq!(uninit["ok"], true);
    assert_eq!(uninit["data"]["initialized"], false);
    assert_eq!(uninit["data"]["prompts"], 0);
    assert_eq!(uninit["data"]["versions"], 0);

    let init_out = sandbox.json(&["init", "--format", "json"]);
    assert_eq!(init_out["ok"], true);
    let init = sandbox.json(&["status", "--format", "json"]);
    assert_eq!(init["ok"], true);
    assert_eq!(init["data"]["initialized"], true);
    assert_eq!(init["data"]["prompts"], 0);
    assert_eq!(init["data"]["versions"], 0);
}

#[test]
fn not_found_exit_code() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init", "--format", "json"]);
    let out = sandbox.run(&["show", "does-not-exist", "--format", "json"]);
    assert_eq!(out.status.code(), Some(3));
    let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["error"]["code"], "not_found");
}

#[test]
fn merge_driver_clean_and_conflict() {
    let sandbox = Sandbox::new();
    let base = sandbox.0.join("base.jsonl");
    let ours = sandbox.0.join("ours.jsonl");
    let theirs = sandbox.0.join("theirs.jsonl");

    fs::write(&base, "{\"id\":\"a\",\"v\":1}\n").unwrap();
    fs::write(&ours, "{\"id\":\"a\",\"v\":1}\n{\"id\":\"b\",\"v\":2}\n").unwrap();
    fs::write(&theirs, "{\"id\":\"a\",\"v\":1}\n{\"id\":\"c\",\"v\":3}\n").unwrap();

    let clean = sandbox.run(&[
        "merge-driver",
        base.to_str().unwrap(),
        ours.to_str().unwrap(),
        theirs.to_str().unwrap(),
    ]);
    assert!(
        clean.status.success(),
        "{}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let merged = fs::read_to_string(&ours).unwrap();
    assert!(merged.contains("\"id\":\"b\""));
    assert!(merged.contains("\"id\":\"c\""));

    fs::write(&ours, "{\"id\":\"a\",\"v\":2}\n").unwrap();
    fs::write(&theirs, "{\"id\":\"a\",\"v\":3}\n").unwrap();
    let conflict = sandbox.run(&[
        "merge-driver",
        base.to_str().unwrap(),
        ours.to_str().unwrap(),
        theirs.to_str().unwrap(),
    ]);
    assert!(!conflict.status.success());
}

#[test]
fn emit_rejects_traversal_and_absolute_paths() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    sandbox.json(&["create", "safe", "--body", "hello"]);

    let prompts_path = sandbox.0.join(".canopy/prompts.jsonl");
    let raw = fs::read_to_string(&prompts_path).unwrap();

    // Test emit_dir with ..
    let bad_dir = raw.replace(
        "\"name\":\"safe\"",
        "\"name\":\"safe\",\"emit_dir\":\"../escape\"",
    );
    fs::write(&prompts_path, &bad_dir).unwrap();
    let out = sandbox.run(&["emit", "safe"]);
    assert!(!out.status.success());

    // Test emit_dir with absolute path
    let abs_dir = raw.replace(
        "\"name\":\"safe\"",
        "\"name\":\"safe\",\"emit_dir\":\"/tmp/escape\"",
    );
    fs::write(&prompts_path, &abs_dir).unwrap();
    let out = sandbox.run(&["emit", "safe"]);
    assert!(!out.status.success());

    // Test emit_as with ..
    let bad_as = raw.replace(
        "\"name\":\"safe\"",
        "\"name\":\"safe\",\"emit_as\":\"../escape.md\"",
    );
    fs::write(&prompts_path, &bad_as).unwrap();
    let out = sandbox.run(&["emit", "safe"]);
    assert!(!out.status.success());

    // Test emit_as with absolute path
    let abs_as = raw.replace(
        "\"name\":\"safe\"",
        "\"name\":\"safe\",\"emit_as\":\"/tmp/escape.md\"",
    );
    fs::write(&prompts_path, &abs_as).unwrap();
    let out = sandbox.run(&["emit", "safe"]);
    assert!(!out.status.success());
}

#[test]
fn init_from_subdirectory_writes_gitattributes_at_root() {
    let sandbox = Sandbox::new();
    let sub = sandbox.0.join("nested/dir");
    fs::create_dir_all(&sub).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_canopy"))
        .current_dir(&sandbox.0)
        .args(["init"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(sandbox.0.join(".gitattributes").exists());
    assert!(!sub.join(".gitattributes").exists());
}

#[test]
fn invalid_cli_flags_with_machine_mode_emit_failure_envelope() {
    let sandbox = Sandbox::new();
    for flag in ["--robot", "--format=json"] {
        let out = sandbox.run(&[flag, "--nonexistent-flag"]);
        assert_eq!(out.status.code(), Some(2));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!("expected JSON envelope on stdout for {flag}, got `{stdout}`: {e}")
        });
        assert_eq!(parsed["ok"], false);
        assert_eq!(parsed["error"]["code"], "usage");
    }
}

#[test]
fn concurrent_list_render_and_archived_update_rejection() {
    let sandbox = Sandbox::new();
    sandbox.json(&["init"]);
    sandbox.json(&["create", "p1", "--body", "hello"]);

    let handles: Vec<_> = (0..4)
        .map(|i| {
            let dir = sandbox.0.clone();
            std::thread::spawn(move || {
                let args = if i % 2 == 0 {
                    vec!["list"]
                } else {
                    vec!["render", "p1"]
                };
                let out = Command::new(env!("CARGO_BIN_EXE_canopy"))
                    .current_dir(&dir)
                    .args(&args)
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "concurrent command failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }

    sandbox.json(&["archive", "p1"]);
    let update_archived = sandbox.run(&["update", "p1", "--body", "new"]);
    assert!(!update_archived.status.success());
}

#[test]
fn init_in_git_repo_configures_merge_driver_and_replaces_union() {
    let sandbox = Sandbox::new();
    let git_init = Command::new("git")
        .arg("-C")
        .arg(&sandbox.0)
        .args(["init"])
        .output()
        .unwrap();
    assert!(git_init.status.success());

    fs::write(
        sandbox.0.join(".gitattributes"),
        ".canopy/*.jsonl merge=union\n*.md merge=custom\n",
    )
    .unwrap();

    sandbox.json(&["init"]);

    let attrs = fs::read_to_string(sandbox.0.join(".gitattributes")).unwrap();
    assert!(!attrs.contains("merge=union"), "legacy union remained: {attrs}");
    assert!(attrs.contains(".canopy/*.jsonl merge=canopy-jsonl"));
    assert!(attrs.contains("*.md merge=custom"));
    assert!(attrs.contains(".canopy/prompts.jsonl merge=canopy-jsonl"));
    assert!(attrs.contains(".canopy/schemas.jsonl merge=canopy-jsonl"));

    let driver = Command::new("git")
        .arg("-C")
        .arg(&sandbox.0)
        .args(["config", "--get", "merge.canopy-jsonl.driver"])
        .output()
        .unwrap();
    assert!(driver.status.success());
    assert_eq!(
        String::from_utf8_lossy(&driver.stdout).trim(),
        "canopy merge-driver %O %A %B %P"
    );

    let name = Command::new("git")
        .arg("-C")
        .arg(&sandbox.0)
        .args(["config", "--get", "merge.canopy-jsonl.name"])
        .output()
        .unwrap();
    assert!(name.status.success());
    assert_eq!(
        String::from_utf8_lossy(&name.stdout).trim(),
        "canopy JSONL 3-way merge by row id"
    );

    let doctor = sandbox.json(&["--format", "json", "doctor"]);
    assert_eq!(doctor["data"]["merge_strategy"]["status"], "ok");
    assert_eq!(doctor["data"]["merge_strategy"]["prompts"], "canopy-jsonl");
    assert_eq!(doctor["data"]["merge_strategy"]["schemas"], "canopy-jsonl");
    assert_eq!(
        doctor["data"]["merge_strategy"]["driver"],
        "canopy merge-driver %O %A %B %P"
    );
}

#[test]
fn doctor_flags_union_missing_and_unregistered_merge_strategy() {
    let sandbox = Sandbox::new();
    let git_init = Command::new("git")
        .arg("-C")
        .arg(&sandbox.0)
        .args(["init"])
        .output()
        .unwrap();
    assert!(git_init.status.success());

    sandbox.json(&["init"]);

    // Unset driver -> unregistered
    let unset = Command::new("git")
        .arg("-C")
        .arg(&sandbox.0)
        .args(["config", "--unset", "merge.canopy-jsonl.driver"])
        .output()
        .unwrap();
    assert!(unset.status.success());
    let doctor_unreg = sandbox.json(&["--format", "json", "doctor"]);
    assert_eq!(doctor_unreg["data"]["merge_strategy"]["status"], "unregistered");

    // Legacy union -> union
    fs::write(
        sandbox.0.join(".gitattributes"),
        ".canopy/prompts.jsonl merge=union\n.canopy/schemas.jsonl merge=union\n",
    )
    .unwrap();
    let doctor_union = sandbox.json(&["--format", "json", "doctor"]);
    assert_eq!(doctor_union["data"]["merge_strategy"]["status"], "union");

    // Missing .gitattributes -> missing
    fs::remove_file(sandbox.0.join(".gitattributes")).unwrap();
    let doctor_missing = sandbox.json(&["--format", "json", "doctor"]);
    assert_eq!(doctor_missing["data"]["merge_strategy"]["status"], "missing");
}

#[test]
fn merge_driver_accepts_optional_fourth_path_arg() {
    let sandbox = Sandbox::new();
    let base = sandbox.0.join("base.jsonl");
    let ours = sandbox.0.join("ours.jsonl");
    let theirs = sandbox.0.join("theirs.jsonl");
    fs::write(&base, "{\"id\":\"1\",\"v\":1}\n").unwrap();
    fs::write(&ours, "{\"id\":\"1\",\"v\":1}\n").unwrap();
    fs::write(&theirs, "{\"id\":\"1\",\"v\":2}\n").unwrap();

    let out = sandbox.run(&[
        "merge-driver",
        base.to_str().unwrap(),
        ours.to_str().unwrap(),
        theirs.to_str().unwrap(),
        ".canopy/prompts.jsonl",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let merged = fs::read_to_string(&ours).unwrap();
    assert!(merged.contains("\"v\":2"));
}

#[test]
fn sync_status_and_commit_are_scoped_to_canopy() {
    let sandbox = Sandbox::new();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Canopy Tests"]);
    git(&["config", "user.email", "canopy@example.invalid"]);
    fs::create_dir_all(sandbox.0.join(".canopy")).unwrap();
    fs::write(sandbox.0.join(".canopy/.gitignore"), "*.lock\n").unwrap();
    fs::write(sandbox.0.join(".canopy/prompts.jsonl"), "{}\n").unwrap();
    git(&["add", ".canopy"]);
    git(&["commit", "-qm", "initial"]);

    let index = sandbox.0.join(".git/index");
    let clean_index = fs::read(&index).unwrap();
    let clean = sandbox.json(&["sync", "--status"]);
    assert_eq!(clean["data"]["uncommitted"], false);
    assert_eq!(fs::read(&index).unwrap(), clean_index);
    fs::write(sandbox.0.join(".canopy/prompts.jsonl"), "{\"a\":1}\n").unwrap();
    fs::write(sandbox.0.join("other.txt"), "keep staged\n").unwrap();
    git(&["add", "other.txt"]);
    let dirty_index = fs::read(&index).unwrap();
    let dirty = sandbox.json(&["sync", "--status"]);
    assert_eq!(dirty["data"]["uncommitted"], true);
    assert_eq!(fs::read(&index).unwrap(), dirty_index);
    let refused = sandbox.run(&["sync"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stdout).contains("unrelated staged paths"));
    git(&["reset", "other.txt"]);
    let committed = sandbox.json(&["sync"]);
    assert_eq!(committed["data"]["committed"], true);
    let names = Command::new("git")
        .args(["show", "--pretty=format:", "--name-only", "HEAD"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&names.stdout).trim(),
        ".canopy/prompts.jsonl"
    );
    assert!(sandbox.run(&["sync"]).status.success());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        fs::write(sandbox.0.join(".canopy/prompts.jsonl"), "{\"b\":2}\n").unwrap();
        let shim = sandbox.0.join("git-shim");
        fs::create_dir_all(&shim).unwrap();
        let real_git = Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap();
        let real_git = String::from_utf8(real_git.stdout)
            .unwrap()
            .trim()
            .to_owned();
        let wrapper = shim.join("git");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nif [ \"$1\" = commit ]; then\n  {real_git} add other.txt\nfi\nexec {real_git} \"$@\"\n"
            ),
        )
        .unwrap();
        let mut permissions = fs::metadata(&wrapper).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&wrapper, permissions).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_canopy"))
            .args(["sync"])
            .current_dir(&sandbox.0)
            .env(
                "PATH",
                format!("{}:{}", shim.display(), std::env::var("PATH").unwrap()),
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        let names = Command::new("git")
            .args(["show", "--pretty=format:", "--name-only", "HEAD"])
            .current_dir(&sandbox.0)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&names.stdout).trim(),
            ".canopy/prompts.jsonl"
        );
        let staged = Command::new("git")
            .args(["diff", "--cached", "--name-only"])
            .current_dir(&sandbox.0)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&staged.stdout).trim(), "other.txt");
    }
}

#[test]
fn sync_ignores_runtime_files_without_ignore_rules() {
    let sandbox = Sandbox::new();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Canopy Tests"]);
    git(&["config", "user.email", "canopy@example.invalid"]);
    let canopy = sandbox.0.join(".canopy");
    fs::create_dir_all(&canopy).unwrap();
    fs::write(canopy.join("prompts.jsonl"), "{}\n").unwrap();
    fs::write(canopy.join("schemas.jsonl"), "").unwrap();
    fs::write(canopy.join("config.yaml"), "project: canopy\n").unwrap();
    fs::write(canopy.join("durable-old.md"), "durable content\n").unwrap();
    fs::write(canopy.join(".gitignore"), "*.lock\n").unwrap();
    git(&[
        "add",
        ".canopy/prompts.jsonl",
        ".canopy/schemas.jsonl",
        ".canopy/config.yaml",
        ".canopy/durable-old.md",
        ".canopy/.gitignore",
    ]);
    git(&["commit", "-qm", "initial"]);

    for (name, contents) in [
        ("index-source.jsonl", "scratch index source\n"),
        ("index.db", "scratch database\n"),
        ("index.db-wal", "scratch wal\n"),
        ("index.db-shm", "scratch shm\n"),
        ("write.lock", "runtime lock\n"),
    ] {
        fs::write(canopy.join(name), contents).unwrap();
    }
    git(&["add", ".canopy/index.db"]);
    let index = sandbox.0.join(".git/index");
    let staged_index = fs::read(&index).unwrap();
    let status = sandbox.json(&["sync", "--status"]);
    assert_eq!(status["data"]["uncommitted"], false);
    assert_eq!(status["data"]["files"].as_array().unwrap().len(), 0);
    assert_eq!(fs::read(&index).unwrap(), staged_index);
    let no_op = sandbox.json(&["sync"]);
    assert_eq!(no_op["data"]["committed"], false);
    assert_eq!(fs::read(&index).unwrap(), staged_index);

    fs::rename(canopy.join("durable-old.md"), canopy.join("durable-new.md")).unwrap();
    fs::write(canopy.join("PRIME.md"), "durable prime override\n").unwrap();
    fs::write(canopy.join("prompts.jsonl"), "{\"new\":true}\n").unwrap();
    fs::write(canopy.join("ignored.lock"), "ignored runtime lock\n").unwrap();
    let committed = sandbox.json(&["sync"]);
    assert_eq!(committed["data"]["committed"], true);
    let names = Command::new("git")
        .args([
            "show",
            "--pretty=format:",
            "--name-only",
            "--no-renames",
            "HEAD",
        ])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    let names = String::from_utf8_lossy(&names.stdout);
    let committed_paths: Vec<_> = names.lines().filter(|path| !path.is_empty()).collect();
    assert!(committed_paths.contains(&".canopy/prompts.jsonl"));
    assert!(committed_paths.contains(&".canopy/PRIME.md"));
    assert!(committed_paths.contains(&".canopy/durable-old.md"));
    assert!(committed_paths.contains(&".canopy/durable-new.md"));
    assert!(!committed_paths.contains(&".canopy/ignored.lock"));
    for runtime in [
        ".canopy/write.lock",
        ".canopy/index-source.jsonl",
        ".canopy/index.db",
        ".canopy/index.db-wal",
        ".canopy/index.db-shm",
    ] {
        assert!(
            !committed_paths.contains(&runtime),
            "{runtime} was committed"
        );
    }
    let staged = Command::new("git")
        .args(["diff", "--cached", "--name-only", "-z"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(
        staged
            .stdout
            .split(|byte| *byte == 0)
            .any(|path| path == b".canopy/index.db")
    );
    for name in [
        "index-source.jsonl",
        "index.db",
        "index.db-wal",
        "index.db-shm",
        "write.lock",
    ] {
        assert!(canopy.join(name).exists(), "{name} was changed or removed");
    }
    let remaining = Command::new("git")
        .args(["status", "--porcelain", "-z", "--untracked-files=all"])
        .current_dir(&sandbox.0)
        .output()
        .unwrap();
    assert!(remaining.status.success());
    assert!(!remaining.stdout.windows(b"ignored.lock".len()).any(|w| w == b"ignored.lock"));
}

#[test]
fn sync_refuses_a_tracked_runtime_lock_without_changing_it() {
    let sandbox = Sandbox::new();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&sandbox.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Canopy Tests"]);
    git(&["config", "user.email", "canopy@example.invalid"]);
    let canopy = sandbox.0.join(".canopy");
    fs::create_dir_all(&canopy).unwrap();
    fs::write(canopy.join("prompts.jsonl"), "{}\n").unwrap();
    fs::write(
        canopy.join("write.lock"),
        "preserve this tracked runtime file\n",
    )
    .unwrap();
    git(&["add", ".canopy/prompts.jsonl", ".canopy/write.lock"]);
    git(&["commit", "-qm", "initial"]);
    fs::write(canopy.join("prompts.jsonl"), "{\"changed\":true}\n").unwrap();

    let refused = sandbox.run(&["sync"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stdout).contains("write.lock is tracked"));
    assert_eq!(
        fs::read_to_string(canopy.join("write.lock")).unwrap(),
        "preserve this tracked runtime file\n"
    );
    assert_eq!(
        fs::read_to_string(canopy.join("prompts.jsonl")).unwrap(),
        "{\"changed\":true}\n"
    );
}
