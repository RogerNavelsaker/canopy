use clap::Parser;

#[derive(Parser)]
#[command(name = "cn", about = "Git-native prompt/spec store with libsql index over JSONL/Markdown")]
struct Cli {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _cli = Cli::parse();
    Ok(())
}
