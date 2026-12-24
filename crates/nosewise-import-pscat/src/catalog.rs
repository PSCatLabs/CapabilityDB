//! The JSON files that describe a pscat release.

use std::collections::BTreeMap;

use serde::Deserialize;

pub const MANIFEST: &str = "gallery/manifest.json";

/// Output of `pscat --capabilities`.
#[derive(Debug, Deserialize)]
pub struct Catalog {
    pub pscat_version: semver::Version,
    pub catalog_signature: Option<String>,
    pub capabilities: Vec<Row>,
}

#[derive(Debug, Deserialize)]
pub struct Row {
    pub name: String,
    pub kind: String,
    pub description: String,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    pub source: String,
    #[serde(default)]
    pub load: String,
    pub example: Option<String>,
    #[serde(default)]
    pub availability: String,
}

#[derive(Debug, Deserialize)]
pub struct Parameter {
    pub name: String,
    pub description: String,
    pub default: Option<String>,
}

/// `gallery/manifest.json`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub pieces: Vec<Piece>,
    pub specimens: Vec<Piece>,
    pub libraries: BTreeMap<String, Library>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Library {
    pub guide: Option<String>,
}

/// A gallery piece, or a specimen, which has fewer fields.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Piece {
    pub id: String,
    pub title: String,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub libraries: Option<Vec<String>>,
    pub source: String,
    pub render: Option<String>,
    pub page: Option<String>,
    pub alt: Option<String>,
    pub blurb: Option<String>,
    pub technique: Option<String>,
}

impl Row {
    /// Description, example and parameters, one unit each.
    pub fn text(&self) -> Vec<String> {
        let mut units = vec![self.description.clone()];
        if !matches!(&*self.availability, "" | "library" | "builtin") {
            units.push(format!("Availability: {}", self.availability));
        }
        if let Some(example) = self.example.as_deref().filter(|e| !e.is_empty()) {
            units.push(format!("Example: {example}"));
        }
        if !self.parameters.is_empty() {
            units.push("Parameters:".into());
        }
        for p in &self.parameters {
            let default = match &p.default {
                Some(d) => format!(" (default {d})"),
                None => String::new(),
            };
            units.push(format!("/{} {}{default}", p.name, p.description));
        }
        units
    }
}
