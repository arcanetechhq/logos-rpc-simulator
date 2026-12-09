mod bedrock;
mod http;
mod scenario;

use std::{
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::json;
use tokio::net::TcpListener;

use crate::scenario::Scenario;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the scenario until the process is stopped.
    Serve {
        scenario: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8787")]
        listen: SocketAddr,
        /// Create a JSON file with the bound URL. Use a new path for each run.
        #[arg(long)]
        ready_file: Option<PathBuf>,
    },
    /// Validate a scenario and all block bodies it references.
    Validate { scenario: PathBuf },
}

#[tokio::main]
async fn main() -> Result<()> {
    match Args::parse().command {
        Command::Serve {
            scenario,
            listen,
            ready_file,
        } => {
            let scenario = Scenario::load(&scenario)?;
            let listener = TcpListener::bind(listen)
                .await
                .with_context(|| format!("bind {listen}"))?;
            let ready = json!({
                "base_url": format!("http://{}", listener.local_addr()?),
                "stage": scenario.stages[0].name,
            });
            let mut line = serde_json::to_vec(&ready)?;
            line.push(b'\n');
            if let Some(path) = ready_file {
                write_ready_file(&path, &line)
                    .with_context(|| format!("create ready file {}", path.display()))?;
            }
            io::stdout().write_all(&line)?;
            io::stdout().flush()?;
            axum::serve(listener, http::router(scenario)).await?;
        }
        Command::Validate { scenario } => {
            Scenario::load(&scenario)?;
            println!("Valid scenario: {}", scenario.display());
        }
    }
    Ok(())
}

fn write_ready_file(path: &Path, contents: &[u8]) -> Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(contents)?;
    file.persist_noclobber(path)?;
    Ok(())
}
