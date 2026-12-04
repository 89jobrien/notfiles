use std::path::{Path, PathBuf};

use crate::adapters::FileStoreImpl;
use crate::ignore::IgnoreMatcher;
use crate::ports::FileStore;
use notcore::reporter::{LinkEvent, Reporter};
use notcore::{Config, NotfilesError};

/// Discover packages filtered by the config's include/exclude lists and
/// platform constraints.
pub fn discover_packages_filtered(
    dotfiles_dir: &Path,
    config: &Config,
) -> Result<Vec<String>, NotfilesError> {
    discover_packages_filtered_with_store(dotfiles_dir, config, &FileStoreImpl)
}

pub fn discover_packages_filtered_with_store(
    dotfiles_dir: &Path,
    config: &Config,
    fs: &dyn FileStore,
) -> Result<Vec<String>, NotfilesError> {
    let root = config.package_root(dotfiles_dir);
    let all = match config.declared_packages() {
        Some(declared) => validate_declared_packages(&root, &declared, fs)?,
        None => discover_packages_with_store(&root, fs)?,
    };
    let filtered: Vec<String> = if let Some(include) = config.included_packages() {
        all.into_iter()
            .filter(|p| include.contains(&p.as_str()))
            .collect()
    } else {
        all.into_iter()
            .filter(|p| !config.is_package_excluded(p))
            .collect()
    };
    // Apply platform filter
    let filtered = filtered
        .into_iter()
        .filter(|p| config.is_package_for_current_platform(p))
        .collect();
    Ok(filtered)
}

/// Check that every declared package is an existing directory under the
/// package root. Typos get a `did you mean` suggestion.
fn validate_declared_packages(
    package_root: &Path,
    declared: &[&str],
    fs: &dyn FileStore,
) -> Result<Vec<String>, NotfilesError> {
    let mut out = Vec::with_capacity(declared.len());
    for name in declared {
        let path = package_root.join(name);
        if fs.is_dir(&path) {
            out.push((*name).to_string());
        } else if fs.exists(&path) {
            return Err(NotfilesError::Validation(format!(
                "declared package '{name}' is not a directory"
            )));
        } else {
            let on_disk = discover_packages_with_store(package_root, fs).unwrap_or_default();
            let refs: Vec<&str> = on_disk.iter().map(|s| s.as_str()).collect();
            let msg = match notcore::suggest_package(name, &refs) {
                Some(s) => format!("{name} (did you mean '{s}'?)"),
                None => (*name).to_string(),
            };
            return Err(NotfilesError::PackageNotFound { name: msg });
        }
    }
    Ok(out)
}

/// Emit a deprecation warning when the config does not declare `packages`
/// and notfiles must fall back to auto-discovering every top-level directory.
/// Call once per run.
pub fn warn_if_auto_discovery(config: &Config, reporter: &dyn Reporter) {
    if config.declared_packages().is_none() {
        reporter.report(&LinkEvent::Warning {
            message: "no `packages` list declared in notfiles.toml; auto-discovering every \
                      top-level directory is deprecated. Declare `packages = [...]` under \
                      [defaults] to choose packages explicitly.",
        });
    }
}

/// Discover available packages (subdirectories of the dotfiles dir).
pub fn discover_packages(dotfiles_dir: &Path) -> Result<Vec<String>, NotfilesError> {
    discover_packages_with_store(dotfiles_dir, &FileStoreImpl)
}

pub fn discover_packages_with_store(
    dotfiles_dir: &Path,
    fs: &dyn FileStore,
) -> Result<Vec<String>, NotfilesError> {
    let mut packages = Vec::new();
    // Auto-discovery fallback (deprecated): declare `packages` in notfiles.toml
    // to avoid linking operational directories like scripts/ or docs/.
    for path in fs.read_dir(dotfiles_dir)? {
        if fs.is_dir(&path) {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            // Skip hidden dirs and common non-package dirs
            if !name.starts_with('.') {
                packages.push(name);
            }
        }
    }
    packages.sort();
    Ok(packages)
}

/// Resolve which packages to operate on: if specific names given, validate them;
/// otherwise discover all.
pub fn resolve_packages(
    dotfiles_dir: &Path,
    requested: &[String],
) -> Result<Vec<String>, NotfilesError> {
    resolve_packages_with_store(dotfiles_dir, requested, &FileStoreImpl)
}

pub fn resolve_packages_with_store(
    dotfiles_dir: &Path,
    requested: &[String],
    fs: &dyn FileStore,
) -> Result<Vec<String>, NotfilesError> {
    resolve_packages_filtered_with_store(dotfiles_dir, requested, &Config::default(), fs)
}

pub fn resolve_packages_filtered_with_store(
    dotfiles_dir: &Path,
    requested: &[String],
    config: &Config,
    fs: &dyn FileStore,
) -> Result<Vec<String>, NotfilesError> {
    let available = discover_packages_filtered_with_store(dotfiles_dir, config, fs)?;
    if requested.is_empty() {
        return Ok(available);
    }
    for name in requested {
        if !available.contains(name) {
            let available_refs: Vec<&str> = available.iter().map(|s| s.as_str()).collect();
            let suggestion = notcore::suggest_package(name, &available_refs);
            let mut msg = name.clone();
            if let Some(s) = suggestion {
                msg = format!("{name} (did you mean '{s}'?)");
            }
            return Err(NotfilesError::PackageNotFound { name: msg });
        }
    }
    Ok(requested.to_vec())
}

/// Recursively walk a package directory and return all file paths (relative to the package dir).
pub fn collect_files(
    package_dir: &Path,
    config: &Config,
    package_name: &str,
) -> Result<Vec<PathBuf>, NotfilesError> {
    collect_files_with_store(package_dir, config, package_name, &FileStoreImpl)
}

pub fn collect_files_with_store(
    package_dir: &Path,
    config: &Config,
    package_name: &str,
    fs: &dyn FileStore,
) -> Result<Vec<PathBuf>, NotfilesError> {
    let patterns = config.ignore_patterns_for(package_name);
    let matcher = IgnoreMatcher::new(&patterns)?;
    let mut files = Vec::new();
    walk_dir(package_dir, package_dir, &matcher, &mut files, fs)?;
    files.sort();
    Ok(files)
}

fn walk_dir(
    base: &Path,
    current: &Path,
    matcher: &IgnoreMatcher,
    files: &mut Vec<PathBuf>,
    fs: &dyn FileStore,
) -> Result<(), NotfilesError> {
    for path in fs.read_dir(current)? {
        // `FileStore::read_dir` yields direct children of `current`, which is under `base`.
        let relative = path
            .strip_prefix(base)
            .expect("read_dir children are under the walk base")
            .to_path_buf();

        if matcher.is_ignored(&relative) {
            continue;
        }

        if fs.is_dir(&path) {
            walk_dir(base, &path, matcher, files, fs)?;
        } else {
            files.push(relative);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_discover_packages() {
        let tmp = TempDir::new().expect("new should succeed");
        fs::create_dir(tmp.path().join("zsh")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("git")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join(".git")).expect("create_dir should succeed");

        let pkgs = discover_packages(tmp.path()).expect("discover_packages should succeed");
        assert_eq!(pkgs, vec!["git", "zsh"]);
    }

    #[test]
    fn test_discover_respects_include_filter() {
        let tmp = TempDir::new().expect("new should succeed");
        fs::create_dir(tmp.path().join("git")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("zsh")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("scripts")).expect("create_dir should succeed");

        let toml_str = r#"
[defaults]
target = "~"
include = ["git", "zsh"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        let pkgs = discover_packages_filtered(tmp.path(), &config)
            .expect("discover_packages_filtered should succeed");
        assert_eq!(pkgs, vec!["git", "zsh"]);
    }

    #[test]
    fn test_discover_respects_exclude_filter() {
        let tmp = TempDir::new().expect("new should succeed");
        fs::create_dir(tmp.path().join("git")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("scripts")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("docs")).expect("create_dir should succeed");

        let toml_str = r#"
[defaults]
target = "~"
exclude = ["scripts", "docs"]
"#;
        let config: Config = toml::from_str(toml_str).expect("from_str should succeed");
        let pkgs = discover_packages_filtered(tmp.path(), &config)
            .expect("discover_packages_filtered should succeed");
        assert_eq!(pkgs, vec!["git"]);
    }

    #[test]
    fn test_resolve_specific_packages() {
        let tmp = TempDir::new().expect("new should succeed");
        fs::create_dir(tmp.path().join("zsh")).expect("create_dir should succeed");
        fs::create_dir(tmp.path().join("git")).expect("create_dir should succeed");

        let pkgs =
            resolve_packages(tmp.path(), &["zsh".into()]).expect("resolve_packages should succeed");
        assert_eq!(pkgs, vec!["zsh"]);
    }

    #[test]
    fn test_resolve_missing_package() {
        let tmp = TempDir::new().expect("new should succeed");
        fs::create_dir(tmp.path().join("zsh")).expect("create_dir should succeed");

        let err = resolve_packages(tmp.path(), &["nope".into()]).unwrap_err();
        assert!(err.to_string().contains("nope"));
    }

    #[test]
    fn test_collect_files_with_ignore() {
        let tmp = TempDir::new().expect("new should succeed");
        let pkg = tmp.path().join("zsh");
        fs::create_dir_all(pkg.join(".config/zsh")).expect("create_dir_all should succeed");
        fs::write(pkg.join(".config/zsh/zshrc"), "# zshrc").expect("write should succeed");
        fs::write(pkg.join("README.md"), "readme").expect("write should succeed");
        fs::write(pkg.join(".DS_Store"), "junk").expect("write should succeed");

        let config = Config::default();
        let files = collect_files(&pkg, &config, "zsh").expect("collect_files should succeed");
        assert_eq!(files, vec![PathBuf::from(".config/zsh/zshrc")]);
    }

    fn mem_repo(dirs: &[&str]) -> crate::adapters::InMemoryFileStore {
        let store = crate::adapters::InMemoryFileStore::new();
        store.add_dir("/repo");
        for d in dirs {
            store.add_dir(format!("/repo/{d}"));
        }
        store
    }

    fn cfg(body: &str) -> Config {
        toml::from_str(&format!("[defaults]\n{body}\n")).expect("config should parse")
    }

    #[test]
    fn test_declared_packages_ignore_non_package_dirs() {
        let store = mem_repo(&["git", "zsh", "scripts", "docs"]);
        let config = cfg("packages = [\"git\", \"zsh\"]");
        let pkgs = discover_packages_filtered_with_store(Path::new("/repo"), &config, &store)
            .expect("should resolve");
        assert_eq!(pkgs, vec!["git", "zsh"]);
    }

    #[test]
    fn test_declared_packages_resolve_under_packages_dir() {
        let store = mem_repo(&["packages", "packages/git", "scripts"]);
        let config = cfg("packages_dir = \"packages\"\npackages = [\"git\"]");
        let pkgs = discover_packages_filtered_with_store(Path::new("/repo"), &config, &store)
            .expect("should resolve");
        assert_eq!(pkgs, vec!["git"]);
    }

    #[test]
    fn test_declared_packages_missing_dir_suggests_typo_fix() {
        let store = mem_repo(&["git", "zsh"]);
        let config = cfg("packages = [\"gti\"]");
        let err = discover_packages_filtered_with_store(Path::new("/repo"), &config, &store)
            .unwrap_err()
            .to_string();
        assert!(err.contains("gti"), "{err}");
        assert!(err.contains("did you mean 'git'"), "{err}");
    }

    #[test]
    fn test_declared_package_that_is_a_file_is_an_error() {
        let store = mem_repo(&["git"]);
        store.add_file("/repo/notes", b"hi");
        let config = cfg("packages = [\"git\", \"notes\"]");
        let err = discover_packages_filtered_with_store(Path::new("/repo"), &config, &store)
            .unwrap_err()
            .to_string();
        assert!(err.contains("notes"), "{err}");
    }

    #[test]
    fn test_exclude_overrides_declared_packages() {
        let store = mem_repo(&["git", "zsh"]);
        let config = cfg("packages = [\"git\", \"zsh\"]\nexclude = [\"zsh\"]");
        let pkgs = discover_packages_filtered_with_store(Path::new("/repo"), &config, &store)
            .expect("should resolve");
        assert_eq!(pkgs, vec!["git"]);
    }

    #[test]
    fn test_resolve_rejects_requested_non_declared_package() {
        let store = mem_repo(&["git", "scripts"]);
        let config = cfg("packages = [\"git\"]");
        let err = resolve_packages_filtered_with_store(
            Path::new("/repo"),
            &["scripts".into()],
            &config,
            &store,
        );
        assert!(err.is_err());
    }

    #[test]
    fn test_auto_discovery_warns_once_through_reporter() {
        use std::cell::RefCell;
        struct Capture(RefCell<Vec<String>>);
        impl notcore::reporter::Reporter for Capture {
            fn report(&self, event: &notcore::reporter::LinkEvent<'_>) {
                if let notcore::reporter::LinkEvent::Warning { message } = event {
                    self.0.borrow_mut().push(message.to_string());
                }
            }
        }
        let rep = Capture(RefCell::new(Vec::new()));
        warn_if_auto_discovery(&Config::default(), &rep);
        assert_eq!(rep.0.borrow().len(), 1);
        assert!(rep.0.borrow()[0].contains("packages"));

        let rep = Capture(RefCell::new(Vec::new()));
        warn_if_auto_discovery(&cfg("packages = [\"git\"]"), &rep);
        assert!(rep.0.borrow().is_empty());
    }
}
