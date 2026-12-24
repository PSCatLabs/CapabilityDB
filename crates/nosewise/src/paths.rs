//! Where the catalog and the model are.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::Error;

/// Used under the platform's data folder.
const FOLDER: &str = "nosewise";
const MODEL: &str = "models/bge-small-en-v1.5";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub data: PathBuf,
    pub model: PathBuf,
}

impl Paths {
    /// A flag wins over a variable, a variable over the default. An empty
    /// variable counts as unset.
    pub fn new(dir: Option<PathBuf>, model_dir: Option<PathBuf>) -> Result<Self, Error> {
        Self::resolve(dir, model_dir, &|name| std::env::var_os(name))
    }

    fn resolve(
        dir: Option<PathBuf>,
        model_dir: Option<PathBuf>,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Result<Self, Error> {
        let var = |name| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let data = dir
            .or_else(|| var("NOSEWISE_HOME"))
            .or_else(|| user_data(&var).map(|d| d.join(FOLDER)))
            .ok_or_else(|| {
                Error::new(
                    "invalid_request",
                    "cannot tell where your data folder is; set NOSEWISE_HOME or pass --dir",
                )
            })?;
        let model = model_dir
            .or_else(|| var("NOSEWISE_MODEL_DIR"))
            .unwrap_or_else(|| data.join(MODEL));
        Ok(Paths { data, model })
    }
}

fn user_data(var: &dyn Fn(&'static str) -> Option<PathBuf>) -> Option<PathBuf> {
    if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        // The XDG specification says to ignore a relative path.
        var("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| var("HOME").map(|h| h.join(".local/share")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(flags: [Option<&str>; 2], vars: &[(&str, &str)]) -> Result<Paths, Error> {
        let [dir, model] = flags.map(|f| f.map(PathBuf::from));
        Paths::resolve(dir, model, &|name| {
            let found = vars.iter().find(|(n, _)| *n == name);
            found.map(|(_, v)| OsString::from(v))
        })
    }

    #[test]
    fn flag_then_variable_then_default() {
        let vars = [
            ("NOSEWISE_HOME", "/home-var"),
            ("NOSEWISE_MODEL_DIR", "/model-var"),
        ];
        let p = resolve([Some("/flag"), Some("/model")], &vars).unwrap();
        assert_eq!((p.data, p.model), ("/flag".into(), "/model".into()));
        let p = resolve([None, None], &vars).unwrap();
        assert_eq!((p.data, p.model), ("/home-var".into(), "/model-var".into()));
        let p = resolve([Some("/flag"), None], &[]).unwrap();
        assert_eq!(p.model, PathBuf::from("/flag").join(MODEL));
    }

    #[cfg(unix)]
    #[test]
    fn the_default_is_in_the_users_data_folder() {
        let p = resolve([None, None], &[("NOSEWISE_HOME", ""), ("HOME", "/h")]).unwrap();
        assert!(p.data.starts_with("/h") && p.data.ends_with(FOLDER));
        assert_eq!(
            resolve([None, None], &[]).unwrap_err().code,
            "invalid_request"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn xdg_data_home_must_be_absolute() {
        let with = |x| resolve([None, None], &[("XDG_DATA_HOME", x), ("HOME", "/h")]).unwrap();
        assert_eq!(with("/x").data, PathBuf::from("/x/nosewise"));
        assert_eq!(with("x").data, PathBuf::from("/h/.local/share/nosewise"));
    }
}
