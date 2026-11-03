use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "notfiles", version, about = "A modern dotfiles manager")]
pub struct Cli {
    /// Path to the dotfiles directory (default: ~/.notfiles)
    #[arg(long, global = true)]
    pub dir: Option<PathBuf>,

    /// Path to the config file (default: ~/.config/notfiles/notfiles.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Show what would be done without making changes
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Show verbose output
    #[arg(long, short, global = true)]
    pub verbose: bool,

    /// Output in JSON format
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

// TODO(install): `notfiles` is not yet installed on PATH. Add `just install` recipe and
//   `mise task` so `nf` / `notfiles` is available without `cargo run`. See Justfile.

// TODO(migrate): Add `notfiles migrate <dir>` that takes a stow/chezmoi repo (from `detect`)
//   and generates a notfiles.toml for it, then bulk-adopts all packages. Should call
//   `detect::detect()`, let the user pick a source, and run `adopt` for each package.

// TODO(doctor): Add `notfiles doctor` — holistic drift detection replacing drift-check.sh.
//   Checks: broken symlinks, unmanaged dotfiles in $HOME, dirty git state, conflicts,
//   packages in dir not listed in notfiles.toml. Should print a summary like `just doctor`.

// TODO(discover): Add `[defaults] discover = true` mode to notfiles.toml so all top-level
//   dirs are treated as packages automatically, without maintaining an explicit `include`
//   list. Opt-in via config, not the default (explicit is safer).

// TODO(edit): Add `notfiles edit <managed-path>` — resolve the source file for a managed
//   symlink and open it in $EDITOR. Quality-of-life shortcut for day-to-day editing.

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a starter notfiles.toml
    Init,

    /// Create symlinks/copies for packages
    Link {
        /// Overwrite existing files (backs up first)
        #[arg(long)]
        force: bool,

        /// Skip creating backups when using --force
        #[arg(long)]
        no_backup: bool,

        /// Specific packages to link (default: all)
        packages: Vec<String>,
    },

    /// Remove managed symlinks/copies
    Unlink {
        /// Specific packages to unlink (default: all)
        packages: Vec<String>,
    },

    /// Find the source package and file behind a managed path
    Which {
        /// Target path to look up (e.g. ~/.gitconfig)
        path: PathBuf,
    },

    /// Show link state per package
    Status {
        /// Specific packages to check (default: all)
        packages: Vec<String>,
    },

    /// Validate config without making changes (CI-friendly)
    Check,

    /// Generate shell completions
    Completions {
        /// Shell to generate for
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },

    /// Show differences between source and target for copy-method packages
    Diff {
        /// Specific packages to diff (default: all copy-method packages)
        packages: Vec<String>,
    },

    /// Auto-detect existing dotfile managers (stow, chezmoi, etc.)
    Detect,

    /// Reconcile declared tools and alias targets with what is installed
    Doctor {
        /// Install declared tools that are missing (`mise install`, `brew install`)
        #[arg(long)]
        fix: bool,

        /// Declare installed crates.io crates that no manifest lists, in the mise config
        #[arg(long)]
        adopt: bool,
    },

    /// Move existing files into a package and replace with symlinks
    Adopt {
        /// Package to adopt files into
        package: String,
        /// File paths (relative to target dir) to adopt
        files: Vec<String>,
    },

    /// Reverse lookup: find which package/source a managed path came from
    Which {
        /// Target path to resolve (e.g. ~/.gitconfig)
        path: PathBuf,
    },

    /// Bootstrap a new machine: clone dotfiles, resolve secrets, link, run hooks
    Bootstrap {
        /// Path to notstrap.toml config
        #[arg(long, default_value = "notstrap.toml")]
        config: PathBuf,

        /// Force re-run of setup hooks
        #[arg(long)]
        force: bool,

        /// Path to age key file (skips Bitwarden and prompt)
        #[arg(long)]
        key_file: Option<PathBuf>,

        /// Path to dotfiles directory (default: ~/dotfiles, per notstrap.toml)
        #[arg(long)]
        dotfiles: Option<PathBuf>,
    },
}
