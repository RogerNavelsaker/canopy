use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use rhizome::{
    index::{self, Source, SourceRecord},
    jsonl,
    lock::{FileLock, LockMode},
    output::Envelope,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Parser)]
#[command(name = "cn", about = "Git-native prompt composition CLI")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Prompt {
    name: String,
    version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extends: Option<String>,
    body: String,
    #[serde(default)]
    pinned: bool,
}

struct Store {
    root: PathBuf,
}

impl Store {
    fn new() -> anyhow::Result<Self> {
        Ok(Self {
            root: std::env::current_dir()?.join(".canopy"),
        })
    }

    fn prompts_path(&self) -> PathBuf {
        self.root.join("prompts.jsonl")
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
            bail!("canopy is not initialized; run `cn init` first");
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
        let db = index::rebuild(
            &db_path,
            &[Source {
                path: source.clone(),
            }],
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
    if !path.exists() {
        jsonl::atomic_write_jsonl::<Prompt>(&path, &[])?;
    }
    let gitignore = Path::new(".gitignore");
    let existing = fs::read_to_string(gitignore).unwrap_or_default();
    if !existing
        .lines()
        .any(|line| line.trim() == ".canopy/index.db*")
    {
        let mut next = existing;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(".canopy/index.db*\n");
        fs::write(gitignore, next)?;
    }
    Ok(serde_json::json!({"directory": ".canopy", "prompts": ".canopy/prompts.jsonl"}))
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
            let prompt = Prompt {
                name,
                version,
                extends,
                body,
                pinned: false,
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
                    prompt.pinned = prompt.version == version;
                }
            }
            store.save(&prompts)?;
            Ok(serde_json::to_value(select_prompt(&prompts, &name)?)?)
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
        .max_by_key(|prompt| (prompt.pinned, prompt.version))
        .with_context(|| format!("prompt `{name}` not found"))
}

fn latest_prompt<'a>(prompts: &'a [Prompt], name: &str) -> anyhow::Result<&'a Prompt> {
    prompts
        .iter()
        .filter(|prompt| prompt.name == name)
        .max_by_key(|prompt| (prompt.pinned, prompt.version))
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
    body.push_str(&prompt.body);
    stack.pop();
    Ok(body)
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    let result = async {
        let store = Store::new()?;
        run(cli.command, &store).await
    }
    .await;
    match (json, result) {
        (true, Ok(data)) => println!("{}", Envelope::success(data).to_json().unwrap()),
        (true, Err(error)) => {
            eprintln!(
                "{}",
                Envelope::<serde_json::Value>::failure("error", format!("{error:#}"))
                    .to_json()
                    .unwrap()
            );
            std::process::exit(1);
        }
        (false, Ok(data)) => match data {
            serde_json::Value::String(text) => println!("{text}"),
            other => println!("{}", serde_json::to_string_pretty(&other).unwrap()),
        },
        (false, Err(error)) => {
            eprintln!("error: {error:#}");
            std::process::exit(1);
        }
    }
}
