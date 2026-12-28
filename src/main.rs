use anyhow::{Context, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use rhizome::{
    completions::CompletionShell,
    doctor,
    index::{self, Source, SourceRecord},
    jsonl,
    lock::{FileLock, LockMode},
    output::{Envelope, ExitCode, OutputMode},
    ui::{self, DiagnosticLevel, Style},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, IsTerminal, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Parser)]
#[command(name = "canopy", about = "Git-native prompt composition CLI")]
struct Cli {
    #[arg(long, global = true, conflicts_with = "format")]
    robot: bool,
    #[arg(long, global = true, conflicts_with = "format")]
    json: bool,
    #[arg(long, global = true, value_parser = ["human", "json", "robot", "toon"])]
    format: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Init,
    Create {
        name: String,
        #[arg(long)]
        extends: Option<String>,
        #[arg(long)]
        body: Option<String>,
    },
    List,
    Show {
        name: String,
    },
    Render {
        name: String,
    },
    Pin {
        name: String,
        version: u64,
    },
    Doctor,
    Completions {
        #[arg(value_enum)]
        shell: ShellArg,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ShellArg {
    Bash,
    Zsh,
    Fish,
    Nushell,
    #[value(name = "powershell")]
    PowerShell,
}

impl From<ShellArg> for CompletionShell {
    fn from(shell: ShellArg) -> Self {
        match shell {
            ShellArg::Bash => Self::Bash,
            ShellArg::Zsh => Self::Zsh,
            ShellArg::Fish => Self::Fish,
            ShellArg::Nushell => Self::Nushell,
            ShellArg::PowerShell => Self::PowerShell,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Prompt {
    #[serde(default)]
    id: String,
    name: String,
    version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default)]
    sections: Vec<Section>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extends: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mixins: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schema: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emit_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emit_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned: Option<u64>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(default)]
    #[serde(rename = "updatedAt")]
    updated_at: String,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Section {
    name: String,
    body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    required: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Schema {
    id: String,
    name: String,
    #[serde(rename = "requiredSections")]
    required_sections: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "optionalSections"
    )]
    optional_sections: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rules: Vec<serde_json::Value>,
    #[serde(rename = "createdAt")]
    created_at: String,
    #[serde(rename = "updatedAt")]
    updated_at: String,
}

impl Prompt {
    fn body(&self) -> String {
        self.sections
            .iter()
            .map(|section| section.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

struct Store {
    root: PathBuf,
}

impl Store {
    fn new() -> anyhow::Result<Self> {
        let cwd = std::env::current_dir()?;
        Ok(Self {
            root: rhizome::find_store_root(&cwd, ".canopy")
                .unwrap_or(cwd)
                .join(".canopy"),
        })
    }

    fn prompts_path(&self) -> PathBuf {
        self.root.join("prompts.jsonl")
    }

    fn schemas_path(&self) -> PathBuf {
        self.root.join("schemas.jsonl")
    }

    fn load(&self) -> anyhow::Result<Vec<Prompt>> {
        let path = self.prompts_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let mut reader = jsonl::open_jsonl(path)?;
        let mut prompts = Vec::new();
        while let Some(prompt) = reader.read_next()? {
            prompts.push(prompt);
        }
        Ok(prompts)
    }

    fn save(&self, prompts: &[Prompt]) -> anyhow::Result<()> {
        jsonl::atomic_write_jsonl(self.prompts_path(), prompts)?;
        Ok(())
    }

    fn lock(&self) -> anyhow::Result<FileLock> {
        fs::create_dir_all(&self.root)?;
        Ok(FileLock::acquire(
            self.root.join("write.lock"),
            LockMode::Exclusive,
            Duration::from_secs(5),
        )?)
    }

    async fn indexed(&self) -> anyhow::Result<Vec<Prompt>> {
        let _lock = self.lock()?;
        let path = self.prompts_path();
        if !path.exists() {
            bail!("canopy is not initialized; run `canopy init` first");
        }
        let records = self
            .load()?
            .iter()
            .map(|p| {
                Ok(SourceRecord {
                    id: format!("{}@{}", p.name, p.version),
                    content: serde_json::to_string(p)?,
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let source = self.root.join("index-source.jsonl");
        jsonl::atomic_write_jsonl(&source, &records)?;
        let db_path = self.root.join("index.db");
        let (db, _) = index::rebuild_if_changed_with_schema_version(
            &db_path,
            &[Source {
                path: source.clone(),
            }],
            1,
        )
        .await?;
        let conn = db.connect()?;
        let mut rows = conn.query("SELECT content FROM records", ()).await?;
        let mut prompts = Vec::new();
        while let Some(row) = rows.next().await? {
            prompts.push(serde_json::from_str(&row.get::<String>(0)?)?);
        }
        let _ = fs::remove_file(source);
        Ok(prompts)
    }
}

fn init(store: &Store) -> anyhow::Result<serde_json::Value> {
    fs::create_dir_all(&store.root)?;
    let path = store.prompts_path();
    if path.exists() {
        bail!(".canopy/ already exists");
    }
    jsonl::atomic_write_jsonl::<Prompt>(&path, &[])?;
    jsonl::atomic_write_jsonl::<Schema>(&store.schemas_path(), &[])?;
    fs::write(
        store.root.join("config.yaml"),
        "project: canopy\nversion: 1\ntargets:\n  default:\n    dir: agents\n    default: true\n",
    )?;
    fs::write(store.root.join(".gitignore"), "*.lock\n")?;
    let attributes = Path::new(".gitattributes");
    let existing = fs::read_to_string(attributes).unwrap_or_default();
    if !existing.contains(".canopy/prompts.jsonl") {
        let mut next = existing;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(".canopy/prompts.jsonl merge=union\n.canopy/schemas.jsonl merge=union\n");
        fs::write(attributes, next)?;
    }
    Ok(
        serde_json::json!({"directory": ".canopy", "prompts": ".canopy/prompts.jsonl", "schemas": ".canopy/schemas.jsonl"}),
    )
}

fn input_body(body: Option<String>) -> anyhow::Result<String> {
    match body {
        Some(body) if body == "-" => {
            let mut input = String::new();
            io::stdin().read_to_string(&mut input)?;
            Ok(input)
        }
        Some(body) => Ok(body),
        None => {
            let mut input = String::new();
            io::stdin().read_to_string(&mut input)?;
            if input.is_empty() {
                bail!("provide --body or pipe prompt text on stdin");
            }
            Ok(input)
        }
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

async fn run(command: Command, store: &Store) -> anyhow::Result<serde_json::Value> {
    match command {
        Command::Init => init(store),
        Command::Create {
            name,
            extends,
            body,
        } => {
            let body = input_body(body)?;
            let _lock = store.lock()?;
            let mut prompts = store.load()?;
            if let Some(parent) = &extends {
                latest_prompt(&prompts, parent)?;
            }
            let version = prompts
                .iter()
                .filter(|prompt| prompt.name == name)
                .map(|prompt| prompt.version)
                .max()
                .unwrap_or(0)
                + 1;
            let created_at = now();
            let id = format!(
                "canopy-{:04x}",
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u16
            );
            let prompt = Prompt {
                id,
                name,
                version,
                description: None,
                sections: vec![Section {
                    name: "body".into(),
                    body,
                    required: None,
                }],
                extends,
                mixins: Vec::new(),
                tags: Vec::new(),
                schema: None,
                emit_as: None,
                emit_dir: None,
                pinned: None,
                status: "active".into(),
                created_at: created_at.clone(),
                updated_at: created_at,
                extra: std::collections::BTreeMap::new(),
            };
            prompts.push(prompt.clone());
            store.save(&prompts)?;
            Ok(serde_json::to_value(prompt)?)
        }
        Command::List => {
            let mut prompts = store.indexed().await?;
            prompts.sort_by(|a, b| a.name.cmp(&b.name).then(a.version.cmp(&b.version)));
            Ok(serde_json::to_value(prompts)?)
        }
        Command::Show { name } => {
            let prompts = store.indexed().await?;
            Ok(serde_json::to_value(select_prompt(&prompts, &name)?)?)
        }
        Command::Render { name } => {
            let prompts = store.indexed().await?;
            let prompt = select_prompt(&prompts, &name)?;
            let body = render_prompt(&prompts, prompt, &mut Vec::new())?;
            Ok(serde_json::Value::String(body))
        }
        Command::Pin { name, version } => {
            let _lock = store.lock()?;
            let mut prompts = store.load()?;
            let selected = prompts
                .iter()
                .any(|prompt| prompt.name == name && prompt.version == version);
            if !selected {
                bail!("prompt `{name}` version {version} not found");
            }
            for prompt in &mut prompts {
                if prompt.name == name {
                    prompt.pinned = (prompt.version == version).then_some(version);
                }
            }
            store.save(&prompts)?;
            Ok(serde_json::to_value(select_prompt(&prompts, &name)?)?)
        }
        Command::Doctor => {
            let source = store.prompts_path();
            let report = doctor::doctor(
                &store.root,
                store.root.join("write.lock"),
                store.root.join("index.db"),
                &[Source { path: source }],
                1,
            )
            .await?;
            Ok(serde_json::json!({
                "store_root_exists": report.store_root_exists,
                "lock_writable": report.lock_writable,
                "index_fresh": report.index_fresh,
                "schema_version": report.schema_version,
            }))
        }
        Command::Completions { shell } => {
            let mut command = Cli::command();
            let mut output = Vec::new();
            rhizome::completions::generate_completions(&mut command, shell.into(), &mut output);
            Ok(serde_json::Value::String(String::from_utf8(output)?))
        }
    }
}

fn select_prompt<'a>(prompts: &'a [Prompt], name: &str) -> anyhow::Result<&'a Prompt> {
    let (base, requested) = name
        .rsplit_once('@')
        .and_then(|(base, version)| {
            version
                .parse::<u64>()
                .ok()
                .map(|version| (base, Some(version)))
        })
        .unwrap_or((name, None));
    prompts
        .iter()
        .filter(|prompt| prompt.name == base && requested.is_none_or(|v| prompt.version == v))
        .max_by_key(|prompt| (prompt.pinned.is_some(), prompt.version))
        .with_context(|| format!("prompt `{name}` not found"))
}

fn latest_prompt<'a>(prompts: &'a [Prompt], name: &str) -> anyhow::Result<&'a Prompt> {
    prompts
        .iter()
        .filter(|prompt| prompt.name == name)
        .max_by_key(|prompt| (prompt.pinned.is_some(), prompt.version))
        .with_context(|| format!("parent prompt `{name}` not found"))
}

fn render_prompt(
    prompts: &[Prompt],
    prompt: &Prompt,
    stack: &mut Vec<String>,
) -> anyhow::Result<String> {
    let key = format!("{}@{}", prompt.name, prompt.version);
    if stack.contains(&key) {
        bail!("prompt inheritance cycle: {} -> {key}", stack.join(" -> "));
    }
    stack.push(key);
    let mut body = if let Some(parent) = &prompt.extends {
        render_prompt(prompts, latest_prompt(prompts, parent)?, stack)?
    } else {
        String::new()
    };
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(&prompt.body());
    stack.pop();
    Ok(body)
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let mode = if cli.robot {
        OutputMode::Robot
    } else if cli.json {
        OutputMode::Json
    } else {
        let mut args = Vec::new();
        if let Some(format) = &cli.format {
            args.extend(["--format", format]);
        }
        OutputMode::resolve(args, std::io::stdout().is_terminal()).unwrap_or(OutputMode::Human)
    };
    let result = async {
        let store = Store::new()?;
        run(cli.command, &store).await
    }
    .await;
    match (mode, result) {
        (OutputMode::Json | OutputMode::Robot, Ok(data)) => {
            println!("{}", ui::json_success(data).unwrap())
        }
        (OutputMode::Json | OutputMode::Robot, Err(error)) => {
            eprintln!("{}", ui::json_error("error", format!("{error:#}")).unwrap());
            std::process::exit(ExitCode::General as i32);
        }
        (OutputMode::Human, Ok(data)) => match data {
            serde_json::Value::String(text) => println!("{text}"),
            other => println!("{}", serde_json::to_string_pretty(&other).unwrap()),
        },
        (OutputMode::Human, Err(error)) => {
            eprintln!(
                "{}",
                ui::diagnostic(
                    DiagnosticLevel::Error,
                    &format!("{error:#}"),
                    Style::for_stdout()
                )
            );
            std::process::exit(ExitCode::General as i32);
        }
        (OutputMode::Toon, Ok(data)) => {
            println!("{}", Envelope::success(data).to_toon().unwrap())
        }
        (OutputMode::Toon, Err(error)) => {
            eprintln!(
                "{}",
                ui::diagnostic(
                    DiagnosticLevel::Error,
                    &format!("{error:#}"),
                    Style::for_stdout()
                )
            );
            std::process::exit(ExitCode::General as i32);
        }
    }
}
