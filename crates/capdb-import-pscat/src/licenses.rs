//! `licenses/assets.json`: ordered globs, the first match decides.

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

pub const FILE: &str = "licenses/assets.json";

#[derive(Debug, Deserialize)]
pub struct Licenses {
    schema: String,
    entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
pub struct Entry {
    pub id: String,
    paths: Vec<String>,
    pub license: String,
    pub copyright: Option<String>,
}

impl Licenses {
    pub fn parse(json: &str) -> Result<Self> {
        let out: Licenses = serde_json::from_str(json).context(FILE)?;
        ensure!(
            out.schema == "pscat-asset-licenses/1",
            "{FILE}: unknown schema {:?}",
            out.schema
        );
        Ok(out)
    }

    pub fn of(&self, path: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.paths.iter().any(|glob| matches(glob, path)))
    }
}

/// `**` is any number of folders, `*` stays within one.
fn matches(glob: &str, path: &str) -> bool {
    let path: Vec<&str> = path.split('/').collect();
    // reached[i]: the globs so far can match the first i components.
    let mut reached = vec![false; path.len() + 1];
    reached[0] = true;
    for part in glob.split('/') {
        let mut next = vec![false; path.len() + 1];
        for i in 0..=path.len() {
            next[i] = match part {
                "**" => reached[i] || (i > 0 && next[i - 1]),
                _ => i > 0 && reached[i - 1] && matches_name(part, path[i - 1]),
            };
        }
        reached = next;
    }
    reached[path.len()]
}

fn matches_name(glob: &str, name: &str) -> bool {
    let mut parts = glob.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(i) = rest.find(part) else {
            return false;
        };
        rest = &rest[i + part.len()..];
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        for (glob, path, expected) in [
            ("**", "a/b/c", true),
            ("**", "a", true),
            ("examples/**", "examples/a/b.ps", true),
            ("examples/**", "example/a", false),
            ("gallery/*.ps", "gallery/x.ps", true),
            ("gallery/*.ps", "gallery/x/y.ps", false),
            ("a/**/z", "a/z", true),
            ("a/**/z", "a/b/c/z", true),
            ("a/**/z", "a/b/c", false),
            ("h/*_bg.jpg", "h/x_bg.jpg", true),
            ("*a*a", "a", false),
            ("*a*a", "xaya", true),
            ("lib/x.ps", "lib/x.psx", false),
        ] {
            assert_eq!(matches(glob, path), expected, "{glob} {path}");
        }
    }

    #[test]
    fn the_first_match_decides() {
        let licenses = Licenses::parse(
            r#"{"schema":"pscat-asset-licenses/1","entries":[
                {"id":"a","paths":["lib/x.ps"],"license":"OFL-1.1"},
                {"id":"b","paths":["**"],"license":"MIT"}]}"#,
        )
        .unwrap();
        assert_eq!(licenses.of("lib/x.ps").unwrap().license, "OFL-1.1");
        assert_eq!(licenses.of("lib/y.ps").unwrap().id, "b");
        assert!(Licenses::parse(r#"{"schema":"other/1","entries":[]}"#).is_err());
    }
}
