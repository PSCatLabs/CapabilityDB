//! The one explicit download.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::bge::{FILES, MODEL, REVISION};
use crate::files::{ModelError, ModelFile, io_error, verify};

/// How far a [`fetch`] has got, over all files together.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub file: &'static str,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// Downloads the pinned model into `dir`, which must be absent, empty, or
/// already hold the verified model (then nothing is downloaded).
///
/// Files are checked in a temporary folder beside `dir` and moved into place
/// together, so `dir` never holds part of a model. No token is read or sent, and the user
/// agent is the HTTP library's. A proxy set in the environment is used.
pub fn fetch(dir: &Path, progress: &mut dyn FnMut(Progress)) -> Result<(), ModelError> {
    let agent = agent();
    fetch_from(dir, &FILES, &|file| open(&agent, file), progress)
}

type Source<'a> = &'a dyn Fn(&ModelFile) -> Result<Box<dyn Read>, ModelError>;

fn fetch_from(
    dir: &Path,
    files: &[ModelFile],
    source: Source,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), ModelError> {
    if !is_free(dir)? {
        return verify(dir, files).map_err(|reason| ModelError::Occupied {
            path: dir.to_owned(),
            reason: Box::new(reason),
        });
    }
    // The same parent, so the final rename stays on one file system.
    let parent = match dir.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent).map_err(io_error(parent))?;
    let staging = tempfile::Builder::new()
        .prefix(".model-fetch-")
        .tempdir_in(parent)
        .map_err(io_error(parent))?;
    // A folder inside the private temporary one, so that it gets normal permissions.
    let complete = staging.path().join("model");
    fs::create_dir(&complete).map_err(io_error(&complete))?;

    let total_bytes = files.iter().map(|f| f.size).sum();
    let mut before = 0;
    for file in files {
        download(&complete.join(file.name), file, source(file)?, &mut |n| {
            progress(Progress {
                file: file.name,
                done_bytes: before + n,
                total_bytes,
            })
        })?;
        before += file.size;
    }
    match fs::rename(&complete, dir) {
        Ok(()) => Ok(()),
        // Another fetch may have finished first.
        Err(_) if verify(dir, files).is_ok() => Ok(()),
        Err(e) => Err(io_error(dir)(e)),
    }
}

/// Absent, or an empty folder.
fn is_free(dir: &Path) -> Result<bool, ModelError> {
    match fs::read_dir(dir) {
        Ok(mut entries) => Ok(entries.next().is_none()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(io_error(dir)(e)),
    }
}

/// Copies at most the expected size, hashing on the way.
fn download(
    path: &Path,
    file: &ModelFile,
    mut input: Box<dyn Read>,
    progress: &mut dyn FnMut(u64),
) -> Result<(), ModelError> {
    let mut output = File::create(path).map_err(io_error(path))?;
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; 64 * 1024];
    let wrong_size = |found| ModelError::Size {
        path: file.name.into(),
        expected: file.size,
        found,
    };
    loop {
        let n = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(ModelError::Download {
                    file: file.name,
                    reason: e.to_string(),
                });
            }
        };
        size += n as u64;
        if size > file.size {
            return Err(wrong_size(size));
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n]).map_err(io_error(path))?;
        progress(size);
    }
    if size != file.size {
        return Err(wrong_size(size));
    }
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if found != file.sha256 {
        return Err(ModelError::Hash {
            path: file.name.into(),
            expected: file.sha256,
            found,
        });
    }
    output.sync_all().map_err(io_error(path))
}

fn agent() -> Agent {
    Agent::config_builder()
        // Checked again for every redirect.
        .https_only(true)
        .max_redirects(5)
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // A stalled transfer ends here; a slow one may use the whole hour.
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(60 * 60)))
        .build()
        .new_agent()
}

fn open(agent: &Agent, file: &ModelFile) -> Result<Box<dyn Read>, ModelError> {
    let url = format!(
        "https://huggingface.co/{MODEL}/resolve/{REVISION}/{}",
        file.name
    );
    match get(agent, &url) {
        // `download` enforces the exact size, so no second limit is set here.
        Ok(body) => Ok(Box::new(body.into_reader())),
        Err(e) => Err(ModelError::Download {
            file: file.name,
            reason: e.to_string(),
        }),
    }
}

fn get(agent: &Agent, url: &str) -> Result<ureq::Body, ureq::Error> {
    Ok(agent.get(url).call()?.into_body())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Cursor;

    use super::*;
    use crate::files::tests::{FILES as SMALL, write_good};

    fn serve(a: &'static str, b: &'static str) -> impl Fn(&ModelFile) -> Opened {
        move |file| {
            let body = if file.name == "a.txt" { a } else { b };
            Ok(Box::new(Cursor::new(body)))
        }
    }

    type Opened = Result<Box<dyn Read>, ModelError>;

    fn no_network(_: &ModelFile) -> Opened {
        panic!("nothing should be downloaded")
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_complete_fetch_appears_in_place() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("new/model");
        let seen = RefCell::new(vec![]);
        fetch_from(&dir, &SMALL, &serve("hello", "world!"), &mut |p| {
            assert!(!dir.exists(), "visible before it was complete");
            seen.borrow_mut()
                .push((p.file, p.done_bytes, p.total_bytes));
        })
        .unwrap();
        assert_eq!(names(&dir), ["a.txt", "b.txt"]);
        assert_eq!(names(dir.parent().unwrap()), ["model"]);
        assert_eq!(*seen.borrow(), [("a.txt", 5, 11), ("b.txt", 11, 11)]);

        // The second time, nothing is downloaded.
        fetch_from(&dir, &SMALL, &no_network, &mut |_| {}).unwrap();
    }

    #[test]
    fn a_bad_download_leaves_nothing_behind() {
        for (b, expect) in [
            ("World!", "SHA-256"),
            ("world", "size"),
            ("world!!", "size"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().join("model");
            let e = fetch_from(&dir, &SMALL, &serve("hello", b), &mut |_| {}).unwrap_err();
            assert!(e.to_string().contains(expect), "{b}: {e}");
            assert!(names(root.path()).is_empty(), "{b}");
        }
    }

    #[test]
    fn an_empty_folder_is_used_and_a_foreign_one_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        fetch_from(root.path(), &SMALL, &serve("hello", "world!"), &mut |_| {}).unwrap();

        write_good(root.path());
        fs::write(root.path().join("b.txt"), "mine, not yours").unwrap();
        let e = fetch_from(root.path(), &SMALL, &no_network, &mut |_| {}).unwrap_err();
        assert!(matches!(e, ModelError::Occupied { .. }), "{e}");
        assert_eq!(
            fs::read_to_string(root.path().join("b.txt")).unwrap(),
            "mine, not yours"
        );
    }

    #[test]
    fn plain_http_is_refused_before_connecting() {
        let e = get(&agent(), "http://127.0.0.1:9/").unwrap_err();
        assert!(matches!(e, ureq::Error::RequireHttpsOnly(_)), "{e}");
    }

    /// Needs a public redirector, so it is run by hand.
    #[test]
    #[ignore = "uses the network"]
    fn a_redirect_to_plain_http_is_refused() {
        let url = "https://httpbin.org/redirect-to?url=http%3A%2F%2Fexample.com%2F";
        let e = get(&agent(), url).unwrap_err();
        assert!(matches!(e, ureq::Error::RequireHttpsOnly(_)), "{e}");
    }

    #[test]
    #[ignore = "downloads 134 MB"]
    fn the_real_model_can_be_fetched_and_loaded() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("model");
        let mut bytes = 0;
        let start = std::time::Instant::now();
        fetch(&dir, &mut |p| bytes = p.done_bytes).unwrap();
        println!("fetched {bytes} bytes in {:?}", start.elapsed());
        assert_eq!(
            names(&dir),
            ["config.json", "model.safetensors", "tokenizer.json"]
        );
        crate::BgeSmall::load(&dir).unwrap();
        fetch(&dir, &mut |_| panic!("downloaded again")).unwrap();
    }
}
