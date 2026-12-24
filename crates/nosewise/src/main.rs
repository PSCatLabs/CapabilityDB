use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, ErrorKind, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::{Args, Parser, Subcommand};
use nosewise::paths::Paths;
use nosewise::{Engine, Error, doctor, render, serve_stdio};
use nosewise_core::collection::Collection;
use nosewise_core::search::{ContentRequest, DescribeRequest, MAX_CONTENT_CHARS, SearchRequest};
use nosewise_embed::BgeSmall;
use serde::Serialize;
use serde_json::json;

/// Search collections of skills, libraries, tools and documents, on your own
/// machine. Only `model fetch` uses the network.
#[derive(Parser)]
#[command(name = "nosewise", version)]
struct Cli {
    /// Folder of the catalog. Default: $NOSEWISE_HOME, or your data folder.
    #[arg(long, global = true, value_name = "DIR")]
    dir: Option<PathBuf>,
    /// Folder of the model. Default: $NOSEWISE_MODEL_DIR, or inside --dir.
    #[arg(long, global = true, value_name = "DIR")]
    model_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Add collection files, each replacing the collection with its id.
    Import {
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
    /// Remove a collection.
    Remove { id: String },
    /// List the collections.
    List {
        #[command(flatten)]
        out: Output,
    },
    /// Find resources by what they do, or by exact name.
    Search(Search),
    /// Show one resource: how to use it, its files and what it relates to.
    Describe {
        /// `collection:id`, from a search.
        #[arg(value_name = "REF")]
        reference: String,
        #[command(flatten)]
        out: Output,
    },
    /// Print a file of a resource.
    Get {
        /// `collection:id`, from a search.
        #[arg(value_name = "REF")]
        reference: String,
        /// A path from `search` or `describe`.
        path: String,
        /// For example 10-40, 10- or 10.
        #[arg(long, value_name = "A-B", value_parser = parse_lines)]
        lines: Option<(u32, u32)>,
        /// Longest text in one --json answer. Plain output has no limit.
        #[arg(long, value_name = "N", requires = "json")]
        max_chars: Option<usize>,
        #[command(flatten)]
        out: Output,
    },
    /// The embedding model.
    #[command(subcommand)]
    Model(Model),
    /// Check the catalog, the model and that they fit together.
    Doctor {
        #[command(flatten)]
        out: Output,
    },
    /// Run the MCP server on stdin and stdout.
    Serve,
}

#[derive(Subcommand)]
enum Model {
    /// Download the model (134 MB, MIT) from huggingface.co and check it.
    Fetch,
    /// Print the folder of the model.
    Path {
        #[command(flatten)]
        out: Output,
    },
}

#[derive(Args)]
struct Search {
    /// What you want to do, in plain words, or an exact name.
    #[arg(required = true)]
    query: Vec<String>,
    /// The same request in other words. Repeat for up to 3.
    #[arg(short, long, value_name = "TEXT")]
    rephrased: Vec<String>,
    /// Only this collection. Repeat for more.
    #[arg(short, long = "collection", value_name = "ID")]
    collections: Vec<String>,
    /// Only this kind, for example skill. Repeat for more.
    #[arg(short, long = "kind", value_name = "KIND")]
    kinds: Vec<String>,
    /// Only resources with this tag. Repeat to ask for several at once.
    #[arg(short, long = "tag", value_name = "TAG")]
    tags: Vec<String>,
    /// A version you have, for example node=22.1.0. Repeat for more.
    #[arg(long = "runtime", value_name = "NAME=VERSION", value_parser = parse_runtime)]
    runtimes: Vec<(String, String)>,
    /// Number of results, 1 to 20. Default 5.
    #[arg(short = 'n', long)]
    limit: Option<usize>,
    /// Rough size limit for the --json answer, in tokens of 4 bytes.
    #[arg(long, value_name = "N")]
    token_budget: Option<usize>,
    #[command(flatten)]
    out: Output,
}

#[derive(Args)]
struct Output {
    /// Print the full answer as JSON, the same as the MCP tools return.
    #[arg(long)]
    json: bool,
}

fn parse_lines(s: &str) -> Result<(u32, u32), String> {
    let number = |s: &str| s.trim().parse::<u32>().map_err(|e| format!("{s:?}: {e}"));
    match s.split_once('-') {
        None => number(s).map(|n| (n, n)),
        Some((first, "")) => Ok((number(first)?, u32::MAX)),
        Some((first, last)) => Ok((number(first)?, number(last)?)),
    }
}

fn parse_runtime(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((name, version)) if !name.is_empty() => Ok((name.into(), version.into())),
        _ => Err("write it as name=version".into()),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {}", render::printable(&e.to_string()));
            e.exit_code().into()
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, Error> {
    let paths = Paths::new(cli.dir, cli.model_dir)?;
    let engine = Engine::with_model(paths.data.clone(), paths.model.clone());
    match cli.command {
        Command::Import { files } => import(&paths, &files)?,
        Command::Remove { id } => {
            nosewise_store::remove(&paths.data, &id)?;
            eprintln!("removed {id}");
        }
        Command::List { out } => {
            out.print(&engine.collections()?, |all| render::collections(all))?;
        }
        Command::Search(s) => {
            let request = SearchRequest {
                query: s.query.join(" "),
                rephrased: s.rephrased,
                collections: s.collections,
                kinds: s.kinds,
                tags: s.tags,
                runtimes: BTreeMap::from_iter(s.runtimes),
                limit: s.limit,
                token_budget: s.token_budget,
            };
            s.out.print(&engine.search(&request)?, render::search)?;
        }
        Command::Describe { reference, out } => {
            let description = engine.describe(&DescribeRequest { reference })?;
            out.print(&description, render::describe)?;
        }
        Command::Get {
            reference,
            path,
            lines,
            max_chars,
            out,
        } => {
            let request = ContentRequest {
                reference,
                path,
                lines,
                max_chars,
            };
            match out.json {
                true => out.print(&engine.content(&request)?, render::content)?,
                false => get(&engine, request)?,
            }
        }
        Command::Model(Model::Fetch) => fetch(&paths.model)?,
        Command::Model(Model::Path { out }) => {
            let path = paths.model.display().to_string();
            let value = json!({ "path": path, "exists": paths.model.is_dir() });
            out.print(&value, |_| format!("{path}\n"))?;
        }
        Command::Doctor { out } => {
            let report = doctor::run(&engine, &paths);
            out.print(&report, doctor::Report::plain)?;
            if !report.ok() {
                return Ok(ExitCode::from(4));
            }
        }
        Command::Serve => serve_stdio(engine)?,
    }
    Ok(ExitCode::SUCCESS)
}

impl Output {
    fn print<T: Serialize>(&self, value: &T, plain: impl Fn(&T) -> String) -> Result<(), Error> {
        let text = if self.json {
            let json = serde_json::to_string_pretty(value);
            json.map_err(|e| Error::new("internal", e.to_string()))? + "\n"
        } else {
            plain(value)
        };
        write(&text)
    }
}

/// A file or a pipe gets the exact text, a terminal the harmless form of it.
fn write(text: &str) -> Result<(), Error> {
    let mut out = std::io::stdout();
    let written = if out.is_terminal() {
        out.write_all(render::printable(text).as_bytes())
    } else {
        out.write_all(text.as_bytes())
    };
    match written.and_then(|()| out.flush()) {
        // The reader has seen enough, as with `| head`.
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(()),
        other => other.map_err(|e| Error::new("io", format!("cannot write the output: {e}"))),
    }
}

/// Prints the whole file or range, so that `get ... > file` gives the file.
fn get(engine: &Engine, mut request: ContentRequest) -> Result<(), Error> {
    let last = request.lines.map_or(u32::MAX, |(_, last)| last);
    request.max_chars = Some(MAX_CONTENT_CHARS);
    let mut text = String::new();
    loop {
        let page = engine.content(&request)?;
        text.push_str(&page.text);
        if page.line_cut {
            return Err(Error::new(
                "invalid_request",
                format!(
                    "line {} is longer than {MAX_CONTENT_CHARS} characters and cannot be shown whole",
                    page.lines.1
                ),
            ));
        }
        match page.next_line {
            Some(next) => request.lines = Some((next, last)),
            None => return write(&text),
        }
    }
}

fn import(paths: &Paths, files: &[PathBuf]) -> Result<(), Error> {
    // Read them all first, so that a bad file is found before anything changes.
    let mut collections: Vec<Collection> = Vec::new();
    for file in files {
        let bad =
            |code, e: &dyn std::fmt::Display| Error::new(code, format!("{}: {e}", file.display()));
        let input = File::open(file).map_err(|e| bad("io", &e))?;
        let c =
            Collection::read(BufReader::new(input)).map_err(|e| bad("invalid_collection", &e))?;
        if collections
            .iter()
            .any(|other| other.header.id == c.header.id)
        {
            let id = &c.header.id;
            return Err(bad("invalid_request", &format!("a second file for {id:?}")));
        }
        collections.push(c);
    }
    let model = BgeSmall::load(&paths.model)?;
    for c in &collections {
        let mut shown = Instant::now();
        let report = nosewise_store::import(&paths.data, c, &model, &mut |done, total| {
            if shown.elapsed() > Duration::from_secs(5) {
                shown = Instant::now();
                eprintln!("{}: embedded {done} of {total}", c.header.id);
            }
        })?;
        eprintln!(
            "imported {}: {} resources, {} records ({} embedded, {} unchanged), {} removed",
            report.collection,
            report.resources,
            report.records,
            report.embedded,
            report.reused,
            report.removed
        );
        if report.space_changed {
            eprintln!("the model changed, so the other collections were embedded again too");
        }
    }
    Ok(())
}

fn fetch(dir: &Path) -> Result<(), Error> {
    let mut shown = 0;
    nosewise_embed::fetch(dir, &mut |p| {
        let percent = p.done_bytes * 100 / p.total_bytes.max(1);
        if percent >= shown + 10 {
            shown = percent;
            eprintln!("{percent}% of {} MB", p.total_bytes / 1_000_000);
        }
    })?;
    eprintln!("the model is in {}", dir.display());
    Ok(())
}
