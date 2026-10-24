use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use crate::NotfilesError;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub defaults: Defaults,
    #[serde(default)]
    pub packages: HashMap<String, PackageConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Defaults {
    #[serde(default = "default_target")]
    pub target: String,
    #[serde(default = "default_ignore")]
    pub ignore: Vec<String>,
    /// If set, only these package names are discovered.
    /// Mutually exclusive with `exclude`.
    #[serde(default)]
    pub include: Vec<String>,
    /// If set, these package names are skipped during discovery.
    /// Mutually exclusive with `include`.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Explicit package allowlist. When non-empty, only these top-level
    /// directories are packages. When empty, notfiles falls back to
    /// (deprecated) auto-discovery of every non-hidden top-level directory.
    /// `exclude` and `include` still apply on top of either mode.
    #[serde(default)]
    pub packages: Vec<String>,
    /// Directory, relative to the dotfiles root, that holds the package
    /// directories. When unset, packages sit at the top level of the repo.
    /// With `packages_dir = "packages"`, package `git` lives at `packages/git`.
    #[serde(default)]
    pub packages_dir: Option<String>,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            target: default_target(),
            ignore: default_ignore(),
            include: Vec::new(),
            exclude: Vec::new(),
            packages: Vec::new(),
            packages_dir: None,
        }
    }
}

fn default_target() -> String {
    "~".to_string()
}

fn default_ignore() -> Vec<String> {
    vec![
        ".git".to_string(),
        ".DS_Store".to_string(),
        "README.md".to_string(),
        "LICENSE".to_string(),
        "notfiles.toml".to_string(),
        ".notfiles-state.toml".to_string(),
        ".nothooks-state.toml".to_string(),
        "target".to_string(),
        ".venv".to_string(),
        "venv".to_string(),
        "node_modules".to_string(),
        "__pycache__".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PackageConfig {
    #[serde(default)]
    pub method: Option<Method>,
    pub target: Option<String>,
    #[serde(default)]
    pub ignore: Vec<String>,
    /// If non-empty, this package is only linked on these platforms.
    /// Valid values: "macos", "linux".
    #[serde(default)]
    pub platforms: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    #[default]
    Symlink,
    Copy,
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Method::Symlink => write!(f, "symlink"),
            Method::Copy => write!(f, "copy"),
        }
    }
}

/// Load and deserialize a TOML config file, mapping I/O and parse errors
/// into the caller's crate-specific error type.
pub fn load_toml_file<T, E, ReadError, ParseError>(
    path: &Path,
    read_error: ReadError,
    parse_error: ParseError,
) -> Result<T, E>
where
    T: DeserializeOwned,
    ReadError: FnOnce(&Path, std::io::Error) -> E,
    ParseError: FnOnce(&Path, toml::de::Error) -> E,
{
    let content = std::fs::read_to_string(path).map_err(|err| read_error(path, err))?;
    toml::from_str(&content).map_err(|err| parse_error(path, err))
}

/// Returns the default config path: `~/.config/notfiles/notfiles.toml`.
pub fn default_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("~/.config"))
        .join("notfiles")
        .join("notfiles.toml")
}

/// Returns the default dotfiles directory: `~/.notfiles`.
pub fn default_dotfiles_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("~"))
        .join(".notfiles")
}

impl Config {
    /// Load config from an explicit path. Returns `Config::default()` if the file does not exist.
    pub fn load_from(config_path: &Path) -> Result<Self, NotfilesError> {
        if !config_path.exists() {
            return Ok(Config::default());
        }
        let content = std::fs::read_to_string(config_path).map_err(|e| {
            NotfilesError::Config(format!("reading {}: {e}", config_path.display()))
        })?;
        let config: Config = toml::from_str(&content).map_err(|e| {
            NotfilesError::Config(format!("parsing {}: {e}", config_path.display()))
        })?;
        Ok(config)
    }

    /// Load config from `<dotfiles_dir>/notfiles.toml` (legacy location).
    /// Prefer [`Config::load_from`] with an explicit path in new call sites.
    pub fn load(dotfiles_dir: &Path) -> Result<Self, NotfilesError> {
        Self::load_from(&dotfiles_dir.join("notfiles.toml"))
    }

    pub fn method_for(&self, package: &str) -> Method {
        self.packages
            .get(package)
            .and_then(|p| p.method)
            .unwrap_or_default()
    }

    pub fn target_for(&self, package: &str) -> &str {
        self.packages
            .get(package)
            .and_then(|p| p.target.as_deref())
            .unwrap_or(&self.defaults.target)
    }

    /// Returns the include list if non-empty, or None (meaning all).
    pub fn included_packages(&self) -> Option<Vec<&str>> {
        if self.defaults.include.is_empty() {
            None
        } else {
            let mut v: Vec<&str> = self.defaults.include.iter().map(|s| s.as_str()).collect();
            v.sort();
            Some(v)
        }
    }

    /// Directory that contains the package directories: the dotfiles root, or
    /// `<root>/<packages_dir>` when `packages_dir` is configured.
    pub fn package_root(&self, dotfiles_dir: &Path) -> PathBuf {
        match self.defaults.packages_dir.as_deref() {
            Some(dir) => dotfiles_dir.join(dir),
            None => dotfiles_dir.to_path_buf(),
        }
    }

    /// Returns the explicitly declared package list (sorted), or None when
    /// the config relies on auto-discovery.
    pub fn declared_packages(&self) -> Option<Vec<&str>> {
        if self.defaults.packages.is_empty() {
            None
        } else {
            let mut v: Vec<&str> = self.defaults.packages.iter().map(|s| s.as_str()).collect();
            v.sort();
            v.dedup();
            Some(v)
        }
    }

    /// Returns true if this package name appears in the exclude list.
    pub fn is_package_excluded(&self, name: &str) -> bool {
        self.defaults.exclude.iter().any(|e| e == name)
    }

    /// Validate config invariants. Returns Err if include and exclude
    /// are both non-empty.
    pub fn validate(&self) -> Result<(), NotfilesError> {
        if !self.defaults.include.is_empty() && !self.defaults.exclude.is_empty() {
            return Err(NotfilesError::Validation(
                "include and exclude are mutually exclusive".into(),
            ));
        }
        for name in &self.defaults.packages {
            let bad = name.is_empty()
                || name == "."
                || name == ".."
                || name.contains('/')
                || name.contains('\\');
            if bad {
                return Err(NotfilesError::Validation(format!(
                    "invalid package name {name:?} in `packages`: must be a single top-level directory name"
                )));
            }
        }
        if let Some(dir) = &self.defaults.packages_dir {
            // Every component must be a normal name, so the directory cannot be
            // absolute, empty, `.`, or escape the dotfiles root with `..`.
            let normal_only = Path::new(dir)
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            if dir.is_empty() || !normal_only {
                return Err(NotfilesError::Validation(format!(
                    "invalid `packages_dir` {dir:?}: must be a relative path inside the dotfiles directory"
                )));
            }
        }
        Ok(())
    }

    /// Returns true if the package should be linked on the current OS.
    /// Empty platforms list means "all platforms".
    pub fn is_package_for_current_platform(&self, package: &str) -> bool {
        let platforms = match self.packages.get(package) {
            Some(pkg) if !pkg.platforms.is_empty() => &pkg.platforms,
            _ => return true,
        };
        let current = if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else {
            return false;
        };
        platforms.iter().any(|p| p == current)
    }

    pub fn ignore_patterns_for(&self, package: &str) -> Vec<&str> {
        let mut patterns: Vec<&str> = self.defaults.ignore.iter().map(|s| s.as_str()).collect();
        if let Some(pkg) = self.packages.get(package) {
            for p in &pkg.ignore {
                patterns.push(p.as_str());
            }
        }
        patterns
    }
}

/// Suggest the closest package name if the user made a typo.
/// Returns None if no close match (distance > 2).
pub fn suggest_package<'a>(name: &str, available: &[&'a str]) -> Option<&'a str> {
    available
        .iter()
        .filter_map(|candidate| {
            let dist = strsim::damerau_levenshtein(name, candidate);
            if dist <= 2 {
                Some((*candidate, dist))
            } else {
                None
            }
        })
        .min_by_key(|(_, d)| *d)
        .map(|(name, _)| name)
}

pub fn starter_toml() -> String {
    let ignore_list = default_ignore()
        .iter()
        .map(|entry| format!("{entry:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"[defaults]
target = "~"
ignore = [{ignore_list}]

# Explicit package list: only these top-level directories are linked.
# packages = ["git", "zsh"]

# [packages.ssh]
# method = "copy"
# ignore = ["known_hosts"]
#
# [packages.scripts]
# target = "~/bin"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("notcore-{name}-{}.toml", std::process::id()))
    }

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.defaults.target, "~");
        assert!(config.defaults.ignore.contains(&".git".to_string()));
        assert_eq!(config.method_for("anything"), Method::Symlink);
        assert_eq!(config.target_for("anything"), "~");
    }

    #[test]
    fn test_default_ignore_includes_build_dirs_and_venvs() {
        let ignore = default_ignore();
        for entry in ["target", ".venv", "venv", "node_modules", "__pycache__"] {
            assert!(
                ignore.contains(&entry.to_string()),
                "default_ignore() missing {entry:?}"
            );
        }
    }

    #[test]
    fn test_starter_toml_ignore_list_matches_default_ignore() {
        let config: Config = toml::from_str(&starter_toml()).unwrap();
        for entry in default_ignore() {
            assert!(
                config.defaults.ignore.contains(&entry),
                "starter_toml()'s ignore list is missing {entry:?} from default_ignore()"
            );
        }
    }

    #[test]
    fn test_include_filter_restricts_packages() {
        let toml_str = r#"
[defaults]
target = "~"
ignore = [".git"]
include = ["git", "zsh", "nushell"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        assert_eq!(
            config.included_packages(),
            Some(vec!["git", "nushell", "zsh"]),
        );
    }

    #[test]
    fn test_exclude_filter_blocks_packages() {
        let toml_str = r#"
[defaults]
target = "~"
ignore = [".git"]
exclude = ["scripts", "docs", "tests"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        assert!(config.is_package_excluded("scripts"));
        assert!(!config.is_package_excluded("zsh"));
    }

    #[test]
    fn test_include_and_exclude_mutual_exclusion() {
        let toml_str = r#"
[defaults]
target = "~"
include = ["git"]
exclude = ["scripts"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_declared_packages_parsed_and_sorted() {
        let config: Config = toml::from_str("[defaults]\npackages = [\"zsh\", \"git\"]\n")
            .expect("from_str should succeed");
        assert_eq!(config.declared_packages(), Some(vec!["git", "zsh"]));
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_no_declared_packages_returns_none() {
        assert_eq!(Config::default().declared_packages(), None);
    }

    #[test]
    fn test_declared_packages_reject_path_traversal() {
        for bad in ["../etc", "a/b", "/abs", "..", ".", "", "a\\\\b"] {
            let config: Config = toml::from_str(&format!("[defaults]\npackages = [\"{bad}\"]\n"))
                .expect("from_str should succeed");
            assert!(config.validate().is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn test_declared_packages_allow_exclude_override() {
        let config: Config =
            toml::from_str("[defaults]\npackages = [\"git\"]\nexclude = [\"git\"]\n")
                .expect("from_str should succeed");
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_package_root_defaults_to_dotfiles_dir() {
        let root = Path::new("/dots");
        assert_eq!(Config::default().package_root(root), PathBuf::from("/dots"));
    }

    #[test]
    fn test_package_root_uses_packages_dir() {
        let config: Config = toml::from_str("[defaults]\npackages_dir = \"packages\"\n")
            .expect("from_str should succeed");
        assert_eq!(
            config.package_root(Path::new("/dots")),
            PathBuf::from("/dots/packages")
        );
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_packages_dir_rejects_escapes_and_absolute_paths() {
        for bad in ["", "/etc", "../outside", "packages/../x", "."] {
            let config: Config = toml::from_str(&format!("[defaults]\npackages_dir = \"{bad}\"\n"))
                .expect("from_str should succeed");
            assert!(config.validate().is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn test_no_include_no_exclude_returns_none() {
        let config = Config::default();
        assert_eq!(config.included_packages(), None);
        assert!(!config.is_package_excluded("anything"));
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_platform_filter_linux_only() {
        let toml_str = r#"
[defaults]
target = "~"

[packages.nixos]
platforms = ["linux"]

[packages.git]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        // On macOS this should be false, on Linux true
        if cfg!(target_os = "macos") {
            assert!(!config.is_package_for_current_platform("nixos"));
        } else if cfg!(target_os = "linux") {
            assert!(config.is_package_for_current_platform("nixos"));
        }
        // git has no platform filter — always matches
        assert!(config.is_package_for_current_platform("git"));
        // unknown package — no config entry, always matches
        assert!(config.is_package_for_current_platform("zsh"));
    }

    #[test]
    fn test_platform_filter_macos_only() {
        let toml_str = r#"
[packages.vscode]
platforms = ["macos"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        if cfg!(target_os = "macos") {
            assert!(config.is_package_for_current_platform("vscode"));
        } else {
            assert!(!config.is_package_for_current_platform("vscode"));
        }
    }

    #[test]
    fn test_parse_config() {
        let toml_str = r#"
[defaults]
target = "~"
ignore = [".git"]

[packages.ssh]
method = "copy"
ignore = ["known_hosts"]

[packages.scripts]
target = "~/bin"
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        assert_eq!(config.method_for("ssh"), Method::Copy);
        assert_eq!(config.method_for("scripts"), Method::Symlink);
        assert_eq!(config.target_for("scripts"), "~/bin");
        assert_eq!(config.target_for("ssh"), "~");

        let ssh_ignores = config.ignore_patterns_for("ssh");
        assert!(ssh_ignores.contains(&".git"));
        assert!(ssh_ignores.contains(&"known_hosts"));
    }

    #[test]
    fn load_toml_file_deserializes_config() {
        let path = temp_config_path("load-toml-file-ok");
        std::fs::write(&path, "[defaults]\ntarget = \"~/dotfiles\"\n")
            .expect("test should write temporary config");

        let config: Config = load_toml_file(
            &path,
            |path, err| format!("read {}: {err}", path.display()),
            |path, err| format!("parse {}: {err}", path.display()),
        )
        .expect("temporary config should parse");

        assert_eq!(config.defaults.target, "~/dotfiles");

        std::fs::remove_file(&path).expect("test should remove temporary config");
    }

    #[test]
    fn load_toml_file_maps_parse_error() {
        let path = temp_config_path("load-toml-file-parse-error");
        std::fs::write(&path, "[defaults\ntarget = \"~/dotfiles\"\n")
            .expect("test should write invalid temporary config");

        let result: Result<Config, String> = load_toml_file(
            &path,
            |path, err| format!("read {}: {err}", path.display()),
            |path, err| format!("parse {}: {err}", path.display()),
        );

        let err = result.expect_err("invalid TOML should return parse error");
        assert!(err.contains("parse "));

        std::fs::remove_file(&path).expect("test should remove temporary config");
    }
}
