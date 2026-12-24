use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use nosewise_import::{Warnings, output};
use nosewise_import_pscat::{Options, import};

const MAX_CAPABILITIES: u64 = 16 * 1024 * 1024;

/// Turn a pscat source tree into a collection. Nothing in it is executed.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Source tree of a pscat release.
    #[arg(long)]
    source: PathBuf,
    /// Output of `pscat --capabilities` from the same release.
    #[arg(long)]
    capabilities: PathBuf,
    /// Full commit hash of the source tree.
    #[arg(long)]
    revision: String,
    #[arg(long, default_value = "https://github.com/PSCatLabs/pscat")]
    source_url: String,
    /// Collection id.
    #[arg(long, default_value = "pscat")]
    id: String,
    #[arg(long, default_value = "PSCat libraries, skills and gallery")]
    title: String,
    /// File to write. Defaults to stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

fn main() -> ExitCode {
    output::exit(run(Cli::parse()))
}

fn run(cli: Cli) -> Result<()> {
    let mut capabilities = String::new();
    File::open(&cli.capabilities)
        .and_then(|f| {
            f.take(MAX_CAPABILITIES + 1)
                .read_to_string(&mut capabilities)
        })
        .with_context(|| format!("{}", cli.capabilities.display()))?;
    ensure!(
        capabilities.len() as u64 <= MAX_CAPABILITIES,
        "the capabilities are larger than {MAX_CAPABILITIES} bytes"
    );
    let options = Options {
        id: &cli.id,
        title: &cli.title,
        url: &cli.source_url,
        revision: &cli.revision,
    };
    let mut warnings = Warnings::default();
    let collection = import(&cli.source, &capabilities, &options, &mut warnings)?;
    output::finish(collection, cli.output.as_deref(), warnings)
}
