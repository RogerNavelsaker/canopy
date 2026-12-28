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
        Command::new(env!("CARGO_BIN_EXE_cn"))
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
    assert!(
        fs::read_to_string(sandbox.0.join(".gitignore"))
            .unwrap()
            .contains(".canopy/index.db*")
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
    assert_eq!(shown["data"]["body"], "Updated");
    assert_eq!(sandbox.run(&["render", "review"]).stdout, b"Updated\n");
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
