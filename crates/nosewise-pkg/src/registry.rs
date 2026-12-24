//! A static registry: `index/<namespace>/<name>.json` and `blobs/<sha256>`,
//! in a folder or behind a web address.

use std::fs::{self, File, TryLockError};
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ureq::Agent;
use ureq::http::Uri;

use crate::blobs::{Blobs, make_readable, open, read_capped};
use crate::model::{
    INDEX_FORMAT, Index, Listed, MAX_INDEX_BYTES, MAX_RELEASE_BYTES, check, show, to_json,
};
use crate::pack::Packed;
use crate::{Digest, Error, Name, Result, io_error};

#[derive(Debug)]
pub enum Registry {
    Folder(PathBuf),
    Web { base: String, agent: Agent },
}

impl Registry {
    /// An `https://` address, an `http://` address of this machine, or a folder.
    pub fn open(location: &str) -> Result<Self> {
        if !location.contains("://") {
            let folder = PathBuf::from(location);
            check(folder.is_dir(), || {
                format!("there is no registry folder {}", show(location))
            })?;
            return Ok(Registry::Folder(folder));
        }
        let bad = |why: &str| Error::Invalid(format!("registry {}: {why}", show(location)));
        // Names and passwords would end up in the lockfile.
        if location.contains(['@', '?', '#']) {
            return Err(bad("write the address without a user, ? or #"));
        }
        let uri: Uri = location.parse().map_err(|_| bad("not a web address"))?;
        let host = uri.host().unwrap_or_default();
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") if is_loopback(host) => false,
            _ => return Err(bad("use https; http works only for this machine")),
        };
        Ok(Registry::Web {
            base: location.trim_end_matches('/').to_owned(),
            agent: agent(https),
        })
    }

    /// `None` if the registry does not have the package.
    pub fn index(&self, name: &Name) -> Result<Option<Index>> {
        let what = format!("the index of {name}");
        let Some(input) = self.get(&what, &index_path(name))? else {
            return Ok(None);
        };
        let index = Index::read(&capped(&what, input, MAX_INDEX_BYTES)?)
            .map_err(|e| Error::Invalid(format!("{what}: {e}")))?;
        check(index.name == *name, || {
            format!("{what} is about {}", index.name)
        })?;
        Ok(Some(index))
    }

    /// The bytes of a release document, checked against its hash.
    pub(crate) fn release(&self, what: &str, sha256: &Digest) -> Result<Vec<u8>> {
        let bytes = capped(what, self.blob(what, sha256)?, MAX_RELEASE_BYTES)?;
        let found = Digest::of(&bytes);
        if found != *sha256 {
            return Err(Error::Changed {
                what: what.into(),
                reason: format!("the registry's copy has SHA-256 {found}"),
                expected: sha256.clone(),
            });
        }
        Ok(bytes)
    }

    /// Unchecked and unlimited: the caller knows the hash and the size.
    pub(crate) fn blob(&self, what: &str, sha256: &Digest) -> Result<Box<dyn Read>> {
        self.get(what, &format!("blobs/{sha256}"))?
            .ok_or_else(|| Error::Download {
                what: what.into(),
                reason: format!("the registry does not have blobs/{sha256}"),
            })
    }

    fn get(&self, what: &str, path: &str) -> Result<Option<Box<dyn Read>>> {
        match self {
            Registry::Folder(dir) => Ok(open(&dir.join(path))?.map(|f| Box::new(f) as _)),
            Registry::Web { base, agent } => {
                let failed = |reason: String| Error::Download {
                    what: what.into(),
                    reason: format!("{base}/{path}: {reason}"),
                };
                let response = agent
                    .get(format!("{base}/{path}"))
                    .call()
                    .map_err(|e| failed(e.to_string()))?;
                match response.status().as_u16() {
                    200 => Ok(Some(Box::new(response.into_body().into_reader()))),
                    404 | 410 => Ok(None),
                    status => Err(failed(format!("status {status}"))),
                }
            }
        }
    }
}

fn index_path(name: &Name) -> String {
    format!("index/{name}.json")
}

fn capped(what: &str, input: impl Read, max: u64) -> Result<Vec<u8>> {
    let download = |reason| Error::Download {
        what: what.into(),
        reason,
    };
    read_capped(input, max)
        .map_err(|e| download(e.to_string()))?
        .ok_or_else(|| download(format!("it is over {max} bytes")))
}

fn is_loopback(host: &str) -> bool {
    let ip = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost" || ip.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn agent(https: bool) -> Agent {
    let config = Agent::config_builder()
        // Checked again for every redirect.
        .https_only(https)
        // Without https, a redirect could lead to any machine.
        .max_redirects(if https { 5 } else { 0 })
        .http_status_as_error(false)
        .timeout_resolve(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(15 * 60)));
    let config = if https { config } else { config.proxy(None) };
    config.build().new_agent()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Published {
    New,
    /// The same release was there already.
    Unchanged,
}

/// Adds a release to a registry folder, which is made if it is absent or empty.
/// The index is written last, so readers see the release only when it is whole.
pub fn publish(packed: &Packed, registry: &Path) -> Result<Published> {
    let release = &packed.release;
    let fresh = match fs::read_dir(registry) {
        Ok(mut entries) => entries.next().is_none(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(io_error(registry)(e)),
    };
    if !fresh && !registry.join("index").is_dir() {
        return Err(Error::Refused(format!(
            "{} is not a registry: it has files but no index folder. Name a new or empty folder",
            registry.display()
        )));
    }
    let index_file = registry.join(index_path(&release.package.name));
    let folder = index_file.parent().expect("index/<namespace>");
    fs::create_dir_all(folder).map_err(io_error(folder))?;
    let _lock = lock(
        &registry.join(".publish.lock"),
        "another publish is running",
    )?;

    let mut index = Registry::Folder(registry.to_owned())
        .index(&release.package.name)?
        .unwrap_or_else(|| Index {
            format: INDEX_FORMAT.into(),
            name: release.package.name.clone(),
            releases: Vec::new(),
        });
    let version = &release.package.version;
    if let Some(old) = index.releases.iter().find(|r| r.version == *version) {
        if old.sha256 == packed.sha256 {
            return Ok(Published::Unchanged);
        }
        return Err(Error::Refused(format!(
            "{} is already published with other content ({}). A release never changes: \
             raise the version in package.toml",
            release.label(),
            old.sha256
        )));
    }

    let blobs = Blobs::new(registry.join("blobs"));
    for f in &release.files {
        if !blobs.holds(&f.sha256, f.size)? {
            let path = packed.source.join(&f.path);
            let input = File::open(&path).map_err(io_error(&path))?;
            blobs.put(&f.path, &f.sha256, f.size, input)?;
        }
    }
    blobs.put(
        &release.label(),
        &packed.sha256,
        packed.bytes.len() as u64,
        &packed.bytes[..],
    )?;

    index.releases.push(Listed {
        version: version.clone(),
        sha256: packed.sha256.clone(),
    });
    index.releases.sort_by(|a, b| a.version.cmp(&b.version));
    let bytes = to_json(&index);
    // A reader applies the same limits.
    Index::read(&bytes)?;
    check(bytes.len() as u64 <= MAX_INDEX_BYTES, || {
        format!("the index would be over {MAX_INDEX_BYTES} bytes")
    })?;
    write_whole(&index_file, &bytes)?;
    Ok(Published::New)
}

/// Replaces a file in one step.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().expect("a file in a folder");
    let temp = tempfile::NamedTempFile::new_in(folder).map_err(io_error(folder))?;
    fs::write(temp.path(), bytes).map_err(io_error(temp.path()))?;
    make_readable(temp.as_file()).map_err(io_error(temp.path()))?;
    temp.persist(path).map_err(|e| io_error(path)(e.error))?;
    Ok(())
}

/// Held until the file is dropped, also if the process is killed.
pub(crate) fn lock(path: &Path, busy: &str) -> Result<File> {
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(io_error(path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err(Error::Refused(format!("{busy} ({})", path.display())))
        }
        Err(TryLockError::Error(e)) => Err(io_error(path)(e)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::pack::{pack, tests::source};

    /// Answers every request with what `reply` makes of its path, on a thread
    /// that lives as long as the test process.
    pub fn serve(reply: impl Fn(&str) -> Vec<u8> + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else {
                    continue;
                };
                while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
                let path = first.split(' ').nth(1).unwrap().to_owned();
                // The client may hang up early.
                let _ = stream.write_all(&reply(&path));
            }
        });
        address
    }

    pub fn response(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let length = body.len();
        let head = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n{headers}\r\n"
        );
        [head.as_bytes(), body].concat()
    }

    pub fn serve_folder(dir: PathBuf) -> String {
        serve(move |path| match fs::read(dir.join(&path[1..])) {
            Ok(body) => response("200 OK", "", &body),
            Err(_) => response("404 Not Found", "", b""),
        })
    }

    fn name(s: &str) -> Name {
        s.parse().unwrap()
    }

    #[test]
    fn a_release_is_published_once() {
        let root = tempfile::tempdir().unwrap();
        let registry = root.path().join("registry");
        let dir = source(root.path(), "acme/wash", "1.0.0", "");
        let packed = pack(&dir).unwrap();
        assert_eq!(publish(&packed, &registry).unwrap(), Published::New);
        assert_eq!(publish(&packed, &registry).unwrap(), Published::Unchanged);

        fs::write(dir.join("main.x"), "changed").unwrap();
        let e = publish(&pack(&dir).unwrap(), &registry).unwrap_err();
        assert!(e.to_string().contains("raise the version"), "{e}");
        let index = Registry::open(registry.to_str().unwrap())
            .unwrap()
            .index(&name("acme/wash"))
            .unwrap()
            .unwrap();
        assert_eq!(index.releases.len(), 1);
        assert_eq!(index.releases[0].sha256, packed.sha256);
    }

    #[test]
    fn a_file_changed_while_publishing_is_noticed() {
        let root = tempfile::tempdir().unwrap();
        let dir = source(root.path(), "acme/wash", "1.0.0", "");
        let packed = pack(&dir).unwrap();
        fs::write(dir.join("main.x"), "changed").unwrap();
        let registry = root.path().join("registry");
        assert!(matches!(
            publish(&packed, &registry),
            Err(Error::Changed { .. })
        ));
        let r = Registry::open(registry.to_str().unwrap()).unwrap();
        assert_eq!(r.index(&name("acme/wash")).unwrap(), None);
    }

    #[test]
    fn a_folder_of_something_else_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let packed = pack(&source(root.path(), "acme/wash", "1.0.0", "")).unwrap();
        let e = publish(&packed, root.path()).unwrap_err();
        assert!(e.to_string().contains("not a registry"), "{e}");
        assert!(!root.path().join("index").exists());
    }

    #[test]
    fn only_safe_addresses_are_accepted() {
        for good in [
            "https://example.org/r/",
            "http://127.0.0.1:80/r",
            "http://[::1]:8000",
            "http://localhost:8000",
        ] {
            Registry::open(good).unwrap();
        }
        for bad in [
            "http://example.org",
            "http://127.0.0.1.example.org",
            "http://localhost.example.org",
            "https://user:secret@example.org",
            "http://127.0.0.1:80@example.org",
            "https://example.org/?token=1",
            "file:///etc",
            "ftp://127.0.0.1",
            "https://",
            "/no/such/folder",
        ] {
            assert!(Registry::open(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hostile_answers_are_refused() {
        let index = |path: &str| {
            Registry::open(&serve_one(path))
                .unwrap()
                .index(&name("acme/wash"))
        };
        assert_eq!(index("absent").unwrap(), None);
        for (case, expect) in [
            ("other", "is about acme/other"),
            ("redirect", "status 302"),
            ("error", "status 500"),
            ("endless", "over"),
            ("junk", "expected"),
        ] {
            let e = index(case).unwrap_err().to_string();
            assert!(e.contains(expect), "{case}: {e}");
        }
    }

    /// A server that misbehaves in one way.
    fn serve_one(case: &str) -> String {
        let case = case.to_owned();
        serve(move |_| match case.as_str() {
            "absent" => response("404 Not Found", "", b""),
            "other" => response(
                "200 OK",
                "",
                br#"{"format":"nosewise-index/1","name":"acme/other","releases":[]}"#,
            ),
            "redirect" => response("302 Found", "Location: http://192.0.2.1/\r\n", b""),
            "error" => response("500 Oops", "", b""),
            "endless" => {
                let mut r = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
                r.resize(MAX_INDEX_BYTES as usize + 100_000, b' ');
                r
            }
            _ => response("200 OK", "", b"<html>"),
        })
    }

    #[test]
    fn a_swapped_release_document_is_refused() {
        let url = serve(|_| response("200 OK", "", b"{}"));
        let e = Registry::open(&url)
            .unwrap()
            .release("acme/wash 1.0.0", &Digest::of(b"real"))
            .unwrap_err();
        assert!(matches!(e, Error::Changed { .. }), "{e}");
    }
}
