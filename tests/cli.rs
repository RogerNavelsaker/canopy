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
    let initialized = sandbox.json(&["--json", "init"]);
    assert_eq!(initialized["ok"], true);
    assert!(sandbox.0.join(".canopy/prompts.jsonl").exists());
    assert_eq!(
        fs::read_to_string(sandbox.0.join(".canopy/.gitignore")).unwrap(),
        "*.lock\n"
    );
    assert!(
        fs::read_to_string(sandbox.0.join(".gitattributes"))
            .unwrap()
            .contains(".canopy/prompts.jsonl merge=union")
    );

    sandbox.json(&["create", "base", "--body", "Base"]);
    sandbox.json(&[
        "--json",
        "create",
        "review",
        "--extends",
        "base",
        "--body",
        "Review",
    ]);
    sandbox.json(&["create", "review", "--body", "Updated"]);

    let listed = sandbox.json(&["list", "--json"]);
    assert_eq!(listed["data"].as_array().unwrap().len(), 3);
    let shown = sandbox.json(&["--json", "show", "review"]);
    assert_eq!(shown["data"]["sections"][0]["body"], "Updated");
    assert_eq!(
        serde_json::from_slice::<Value>(&sandbox.run(&["render", "review"]).stdout).unwrap()["data"],
        "Updated"
    );
    let rendered = sandbox.run(&["--json", "render", "review@1"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&rendered.stdout).unwrap()["data"],
        "Base\nReview"
    );

    sandbox.json(&["--json", "pin", "review", "1"]);
    assert_eq!(
        sandbox.json(&["--json", "show", "review"])["data"]["version"],
        1
    );

    fs::remove_file(sandbox.0.join(".canopy/index.db")).unwrap();
    let rebuilt = sandbox.json(&["--json", "list"]);
    assert_eq!(rebuilt["data"].as_array().unwrap().len(), 3);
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
    let listed = sandbox.json(&["--json", "list"]);
    assert_eq!(listed["data"][0]["id"], "canopy-20e6");
    let rendered = sandbox.run(&["--format", "human", "render", "review-agent"]);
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
    let doctor = sandbox.json(&["--json", "doctor"]);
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
