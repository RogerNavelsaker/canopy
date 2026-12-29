use anyhow::{Context, bail};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use rhizome::{
    completions::CompletionShell,
    doctor,
    index::{self, Source, SourceRecord},
    jsonl,
    lock::{FileLock, LockMode},
    output::{Envelope, ExitCode, OutputArgs, OutputMode},
    ui::{self, DiagnosticLevel, Style},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Parser)]
#[command(name = "canopy", version, about = "Git-native prompt composition CLI")]
struct Cli {
    #[command(flatten)]
    output: OutputArgs,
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
    List {
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        extends: Option<String>,
    },
    Update {
        name: String,
        #[arg(long)]
        body: Option<String>,
    },
    Unpin {
        name: String,
    },
    Archive {
        name: String,
    },
    History {
        name: String,
    },
    Diff {
        name: String,
        from: u64,
        to: u64,
    },
    Tree {
        name: String,
    },
    Validate {
        name: String,
    },
    Emit {
        name: String,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    Import {
        path: PathBuf,
    },
    Schema {
        #[command(subcommand)]
        command: SchemaCommand,
    },
    Stats,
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

#[derive(Subcommand)]
enum SchemaCommand {
    Create {
        name: String,
        #[arg(long = "required-section")]
        required_sections: Vec<String>,
        #[arg(long = "optional-section")]
        optional_sections: Vec<String>,
    },
    List,
    Show {
        name: String,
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
    #[serde(rename = "emitAs", alias = "emit_as")]
    emit_as: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "emitDir", alias = "emit_dir")]
    emit_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pinned: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frontmatter: Option<std::collections::BTreeMap<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mulch: Option<serde_json::Value>,
    #[serde(
        default,
        rename = "extendsMulch",
        alias = "extends_mulch",
        skip_serializing_if = "Option::is_none"
    )]
    extends_mulch: Option<serde_json::Value>,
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
            if prompts
                .iter()
                .filter(|p| p.name == name)
                .max_by_key(|p| p.version)
                .is_some_and(|p| p.status != "archived")
            {
                bail!("prompt `{name}` already exists; use update");
            }
            let version = prompts
                .iter()
                .filter(|prompt| prompt.name == name)
                .map(|prompt| prompt.version)
                .max()
                .unwrap_or(0)
                + 1;
            let created_at = now();
            let id = if let Some(previous) = prompts
                .iter()
                .filter(|p| p.name == name)
                .max_by_key(|p| p.version)
            {
                previous.id.clone()
            } else {
                format!(
                    "canopy-{:x}",
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
                )
            };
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
                frontmatter: None,
                mulch: None,
                extends_mulch: None,
                status: "active".into(),
                created_at: created_at.clone(),
                updated_at: created_at,
                extra: std::collections::BTreeMap::new(),
            };
            prompts.push(prompt.clone());
            store.save(&prompts)?;
            Ok(serde_json::to_value(prompt)?)
        }
        Command::List {
            tag,
            status,
            extends,
        } => {
            let mut prompts = store.indexed().await?;
            prompts.retain(|p| {
                tag.as_ref().is_none_or(|t| p.tags.contains(t))
                    && status.as_ref().is_none_or(|s| &p.status == s)
                    && extends
                        .as_ref()
                        .is_none_or(|e| p.extends.as_ref() == Some(e))
            });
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
            let mut selected = prompts
                .iter()
                .find(|p| p.name == name && p.version == version)
                .cloned()
                .with_context(|| format!("prompt `{name}` version {version} not found"))?;
            let latest = prompts
                .iter()
                .filter(|p| p.name == name)
                .max_by_key(|p| p.version)
                .unwrap();
            selected.id = latest.id.clone();
            selected.version = latest.version + 1;
            selected.pinned = Some(version);
            selected.updated_at = now();
            prompts.push(selected.clone());
            store.save(&prompts)?;
            Ok(serde_json::to_value(selected)?)
        }
        Command::Update { name, body } => {
            let body = input_body(body)?;
            let _lock = store.lock()?;
            let mut prompts = store.load()?;
            let mut prompt = latest_prompt(&prompts, &name)?.clone();
            prompt.version += 1;
            prompt.updated_at = now();
            prompt.pinned = None;
            merge_section(
                &mut prompt.sections,
                Section {
                    name: "body".into(),
                    body,
                    required: None,
                },
            );
            prompts.push(prompt.clone());
            store.save(&prompts)?;
            Ok(serde_json::to_value(prompt)?)
        }
        command @ (Command::Unpin { .. } | Command::Archive { .. }) => {
            let (name, archive) = match command {
                Command::Unpin { name } => (name, false),
                Command::Archive { name } => (name, true),
                _ => unreachable!(),
            };
            let _lock = store.lock()?;
            let mut prompts = store.load()?;
            let mut prompt = latest_prompt(&prompts, &name)?.clone();
            prompt.version += 1;
            prompt.updated_at = now();
            if archive {
                prompt.status = "archived".into();
            } else {
                prompt.pinned = None;
            }
            prompts.push(prompt.clone());
            store.save(&prompts)?;
            Ok(serde_json::to_value(prompt)?)
        }
        Command::History { name } => {
            let mut prompts: Vec<_> = store
                .indexed()
                .await?
                .into_iter()
                .filter(|p| p.name == name)
                .collect();
            prompts.sort_by_key(|p| p.version);
            Ok(serde_json::to_value(prompts)?)
        }
        Command::Diff { name, from, to } => {
            let prompts = store.indexed().await?;
            let a = select_prompt(&prompts, &format!("{name}@{from}"))?;
            let b = select_prompt(&prompts, &format!("{name}@{to}"))?;
            let a = serde_json::to_value(a)?;
            let b = serde_json::to_value(b)?;
            let left = a.as_object().unwrap();
            let right = b.as_object().unwrap();
            let keys: std::collections::BTreeSet<_> = left.keys().chain(right.keys()).collect();
            let changes: serde_json::Map<String, serde_json::Value> = keys
                .into_iter()
                .filter_map(|key| {
                    let before = left.get(key);
                    let after = right.get(key);
                    (before != after).then(|| {
                        (
                            key.clone(),
                            serde_json::json!({"before": before, "after": after}),
                        )
                    })
                })
                .collect();
            Ok(serde_json::json!({"name": name, "from": from, "to": to, "changes": changes}))
        }
        Command::Tree { name } => {
            let prompts = store.indexed().await?;
            let prompt = select_prompt(&prompts, &name)?;
            prompt_tree(&prompts, prompt, &mut Vec::new())
        }
        Command::Validate { name } => {
            let prompts = store.indexed().await?;
            let prompt = select_prompt(&prompts, &name)?;
            let sections = resolve_sections(&prompts, prompt, &mut Vec::new())?;
            if let Some(schema_name) = &prompt.schema {
                let schemas = load_schemas(store)?;
                let schema = schemas
                    .iter()
                    .find(|s| &s.name == schema_name)
                    .with_context(|| format!("schema `{schema_name}` not found"))?;
                for name in &schema.required_sections {
                    if !sections.iter().any(|s| &s.name == name) {
                        bail!("missing required section `{name}`");
                    }
                }
            }
            Ok(serde_json::json!({"name": name, "valid": true}))
        }
        Command::Emit { name, output } => {
            let prompts = store.indexed().await?;
            let prompt = select_prompt(&prompts, &name)?;
            let body = render_prompt(&prompts, prompt, &mut Vec::new())?;
            let path = output.unwrap_or_else(|| {
                PathBuf::from(prompt.emit_dir.as_deref().unwrap_or(".")).join(
                    prompt
                        .emit_as
                        .clone()
                        .unwrap_or_else(|| format!("{}.md", prompt.name)),
                )
            });
            let extension = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            let contents = match extension {
                "md" => body,
                "ts" => format!("export default {};\n", serde_json::to_string(&body)?),
                _ => bail!("emit output must end in .md or .ts"),
            };
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, contents)?;
            Ok(serde_json::json!({"path": path}))
        }
        Command::Import { path } => {
            let _lock = store.lock()?;
            let mut prompts = store.load()?;
            let mut reader = jsonl::open_jsonl(path)?;
            let mut count = 0;
            while let Some(prompt) = reader.read_next::<Prompt>()? {
                if prompts.iter().any(|existing| {
                    existing.name == prompt.name && existing.version == prompt.version
                }) {
                    bail!(
                        "prompt `{}` version {} already exists",
                        prompt.name,
                        prompt.version
                    );
                }
                if prompts
                    .iter()
                    .any(|existing| existing.name == prompt.name && existing.id != prompt.id)
                {
                    bail!("prompt `{}` has a different id", prompt.name);
                }
                prompts.push(prompt);
                count += 1;
            }
            store.save(&prompts)?;
            Ok(serde_json::json!({"imported": count}))
        }
        Command::Schema { command } => match command {
            SchemaCommand::Create {
                name,
                required_sections,
                optional_sections,
            } => {
                let _lock = store.lock()?;
                let mut schemas = load_schemas(store)?;
                if schemas.iter().any(|s| s.name == name) {
                    bail!("schema `{name}` already exists");
                }
                let timestamp = now();
                let schema = Schema {
                    id: format!(
                        "schema-{}",
                        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
                    ),
                    name,
                    required_sections,
                    optional_sections,
                    rules: vec![],
                    created_at: timestamp.clone(),
                    updated_at: timestamp,
                };
                schemas.push(schema.clone());
                jsonl::atomic_write_jsonl(store.schemas_path(), &schemas)?;
                Ok(serde_json::to_value(schema)?)
            }
            SchemaCommand::List => Ok(serde_json::to_value(load_schemas(store)?)?),
            SchemaCommand::Show { name } => Ok(serde_json::to_value(
                load_schemas(store)?
                    .into_iter()
                    .find(|s| s.name == name)
                    .with_context(|| format!("schema `{name}` not found"))?,
            )?),
        },
        Command::Stats => {
            let prompts = store.indexed().await?;
            let names: std::collections::HashSet<_> = prompts.iter().map(|p| &p.name).collect();
            Ok(serde_json::json!({"prompts": names.len(), "versions": prompts.len()}))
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
        .max_by_key(|prompt| prompt.version)
        .with_context(|| format!("prompt `{name}` not found"))
}

fn latest_prompt<'a>(prompts: &'a [Prompt], name: &str) -> anyhow::Result<&'a Prompt> {
    prompts
        .iter()
        .filter(|prompt| prompt.name == name)
        .max_by_key(|prompt| prompt.version)
        .with_context(|| format!("parent prompt `{name}` not found"))
}

const MAX_INHERIT_DEPTH: usize = 5;

fn load_schemas(store: &Store) -> anyhow::Result<Vec<Schema>> {
    if !store.schemas_path().exists() {
        return Ok(vec![]);
    }
    let mut reader = jsonl::open_jsonl(store.schemas_path())?;
    let mut schemas = Vec::new();
    while let Some(schema) = reader.read_next()? {
        schemas.push(schema);
    }
    Ok(schemas)
}

fn resolve_sections(
    prompts: &[Prompt],
    prompt: &Prompt,
    stack: &mut Vec<String>,
) -> anyhow::Result<Vec<Section>> {
    let mut sections = Vec::new();
    apply_sections(prompts, prompt, stack, &mut sections)?;
    Ok(sections)
}

fn apply_sections(
    prompts: &[Prompt],
    prompt: &Prompt,
    stack: &mut Vec<String>,
    sections: &mut Vec<Section>,
) -> anyhow::Result<()> {
    let key = format!("{}@{}", prompt.name, prompt.version);
    if stack.contains(&key) {
        bail!("prompt inheritance cycle: {} -> {key}", stack.join(" -> "));
    }
    if stack.len() > MAX_INHERIT_DEPTH {
        bail!("maximum inheritance depth exceeded");
    }
    stack.push(key);
    for parent in prompt.extends.iter().chain(prompt.mixins.iter()) {
        apply_sections(prompts, select_prompt(prompts, parent)?, stack, sections)?;
    }
    for section in &prompt.sections {
        merge_section(sections, section.clone());
    }
    stack.pop();
    Ok(())
}

fn prompt_tree(
    prompts: &[Prompt],
    prompt: &Prompt,
    stack: &mut Vec<String>,
) -> anyhow::Result<serde_json::Value> {
    let key = format!("{}@{}", prompt.name, prompt.version);
    if stack.contains(&key) {
        bail!("prompt inheritance cycle: {} -> {key}", stack.join(" -> "));
    }
    if stack.len() > MAX_INHERIT_DEPTH {
        bail!("maximum inheritance depth exceeded");
    }
    stack.push(key);
    let parent = prompt
        .extends
        .as_ref()
        .map(|name| prompt_tree(prompts, select_prompt(prompts, name)?, stack))
        .transpose()?;
    let mixins = prompt
        .mixins
        .iter()
        .map(|name| prompt_tree(prompts, select_prompt(prompts, name)?, stack))
        .collect::<anyhow::Result<Vec<_>>>()?;
    stack.pop();
    Ok(
        serde_json::json!({"name": prompt.name, "version": prompt.version, "extends": parent, "mixins": mixins}),
    )
}

fn merge_section(sections: &mut Vec<Section>, section: Section) {
    let index = sections.iter().position(|s| s.name == section.name);
    if section.body.is_empty() {
        if let Some(i) = index {
            sections.remove(i);
        }
    } else if let Some(i) = index {
        sections[i] = section;
    } else {
        sections.push(section);
    }
}

fn render_prompt(
    prompts: &[Prompt],
    prompt: &Prompt,
    stack: &mut Vec<String>,
) -> anyhow::Result<String> {
    Ok(resolve_sections(prompts, prompt, stack)?
        .iter()
        .map(|s| s.body.as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}

#[tokio::main]
async fn main() {
    let matches = Cli::command()
        .mut_args(|arg| {
            if ["json", "robot", "format", "quiet"].contains(&arg.get_id().as_str()) {
                arg.global(true)
            } else {
                arg
            }
        })
        .get_matches();
    let cli = Cli::from_arg_matches(&matches).expect("valid arguments");
    let mode = cli.output.resolve();
    let quiet = cli.output.quiet;
    let result = async {
        let store = Store::new()?;
        run(cli.command, &store).await
    }
    .await;
    match result {
        Ok(data) => {
            if quiet {
                return;
            }
            if mode == OutputMode::Human {
                match data {
                    serde_json::Value::String(text) => println!("{text}"),
                    serde_json::Value::Array(items) => {
                        let rows: Vec<Vec<String>> = items
                            .iter()
                            .map(|v| {
                                vec![
                                    v.get("name")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("-")
                                        .to_owned(),
                                    v.get("version").map(|x| x.to_string()).unwrap_or_default(),
                                    v.get("status")
                                        .and_then(|x| x.as_str())
                                        .unwrap_or("")
                                        .to_owned(),
                                ]
                            })
                            .collect();
                        println!("{}", ui::table(&["Name", "Version", "Status"], &rows));
                    }
                    other => {
                        let rows: Vec<Vec<String>> = other
                            .as_object()
                            .map(|o| {
                                o.iter()
                                    .map(|(k, v)| {
                                        vec![
                                            k.clone(),
                                            v.as_str()
                                                .map(str::to_owned)
                                                .unwrap_or_else(|| v.to_string()),
                                        ]
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        println!(
                            "{}\n{}",
                            Style::for_stdout().heading("Result"),
                            ui::table(&["Field", "Value"], &rows)
                        );
                    }
                }
            } else {
                println!("{}", Envelope::success(data).serialize(mode).unwrap());
            }
        }
        Err(error) => {
            if mode == OutputMode::Human {
                eprintln!(
                    "{}",
                    ui::diagnostic(
                        DiagnosticLevel::Error,
                        &format!("{error:#}"),
                        Style::for_stdout()
                    )
                );
            } else {
                println!(
                    "{}",
                    Envelope::<serde_json::Value>::failure("error", format!("{error:#}"))
                        .serialize(mode)
                        .unwrap()
                );
            }
            std::process::exit(ExitCode::General as i32);
        }
    }
}
