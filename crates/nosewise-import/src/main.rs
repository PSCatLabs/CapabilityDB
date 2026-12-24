use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, ensure};
use clap::{Args, Parser, Subcommand};
use nosewise_core::collection::Collection;
use nosewise_import::files::{Limits, Tree};
use nosewise_import::{Provenance, Warnings, check_url, documents, output, skills, spdx};

/// Turn a folder into a collection. Nothing in the folder is executed.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Every Markdown file becomes a document, searchable by section.
    Markdown {
        #[command(flatten)]
        common: Common,
        /// Kind of the resources.
        #[arg(long, default_value = "document")]
        kind: String,
    },
    /// Every folder with a SKILL.md becomes a skill, with all its files.
    Skills {
        #[command(flatten)]
        common: Common,
        /// Kind of the resources.
        #[arg(long, default_value = "skill")]
        kind: String,
    },
}

#[derive(Args)]
struct Common {
    /// Folder to read.
    dir: PathBuf,
    /// Collection id: lowercase letters, digits, `.`, `_`, `-`.
    #[arg(long)]
    id: String,
    /// Title of the collection. Defaults to the id.
    #[arg(long)]
    title: Option<String>,
    /// Where the folder came from, for example a repository.
    #[arg(long)]
    source_url: Option<String>,
    /// Path of the folder below the source URL.
    #[arg(long, default_value = "", requires = "source_url")]
    source_path: String,
    /// Commit, tag or digest of the source.
    #[arg(long, requires = "source_url")]
    revision: Option<String>,
    /// SPDX licence of anything that does not state its own.
    #[arg(long)]
    license: Option<String>,
    /// File to write. Defaults to stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

fn main() -> ExitCode {
    output::exit(run(Cli::parse().command))
}

fn run(command: Command) -> Result<()> {
    let (common, kind, is_skills) = match command {
        Command::Markdown { common, kind } => (common, kind, false),
        Command::Skills { common, kind } => (common, kind, true),
    };
    if let Some(license) = &common.license {
        ensure!(
            spdx(license).is_some(),
            "{license:?} is not an SPDX expression"
        );
    }
    common.source_url.as_deref().map_or(Ok(()), check_url)?;
    let mut warnings = Warnings::default();
    let mut tree = Tree::open(&common.dir, Limits::default(), &mut warnings)?;
    let from = Provenance {
        url: common.source_url,
        revision: common.revision,
        base: common.source_path,
    };
    let title = common.title.as_deref().unwrap_or(&common.id);
    let mut out = Collection {
        header: from.header(&common.id, title),
        ..Default::default()
    };
    let license = common.license;
    if is_skills {
        let mut importer = skills::Importer::new(&kind, license);
        importer.import_all(&mut tree, &from, &mut out, &mut warnings);
    } else {
        let options = documents::Options { kind, license };
        documents::import(&mut tree, &from, &options, &mut out, &mut warnings);
    }
    if out.resources.is_empty() {
        warnings.add("nothing to import was found");
    }
    output::finish(out, common.output.as_deref(), warnings)
}
