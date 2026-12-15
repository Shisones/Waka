use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "waka", about = "Waka - an alpm front-end inspired by nala")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum HistoryAction {
    /// Show full details for a specific transaction
    Info {
        /// Transaction ID
        id: u64,
    },

    /// Reverse a previous transaction
    Undo {
        /// Transaction ID to undo
        id: u64,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Replay a previous transaction
    Redo {
        /// Transaction ID to redo
        id: u64,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Clear Waka's transaction history journal
    Clear {
        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Update package databases (pacman -Sy)
    Update {
        /// Force refresh all sync databases even if up to date (pacman -Syy)
        #[arg(short, long)]
        force: bool,
    },

    /// Upgrade all packages (pacman -Syu)
    #[command()]
    Upgrade {
        /// Remove orphaned packages after upgrade
        #[arg(long)]
        autoremove: bool,

        /// Force refresh all sync databases before upgrading (pacman -Syyu)
        #[arg(short, long)]
        force: bool,

        /// Ignore specific packages during this upgrade (comma-separated or repeated)
        #[arg(long, value_delimiter = ',')]
        ignore: Vec<String>,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Install packages (pacman -S)
    #[command()]
    Install {
        /// Package names or local .pkg.tar.* archives to install
        packages: Vec<String>,

        /// Skip packages that are already installed and up to date
        #[arg(long)]
        needed: bool,

        /// Mark installed targets as dependencies instead of explicit
        #[arg(long)]
        asdeps: bool,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Remove packages, reverse dependencies, unused deps and config files (pacman -Rcns)
    #[command()]
    Remove {
        /// Package names or groups to remove
        packages: Vec<String>,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Remove orphaned packages
    #[command()]
    Autoremove {
        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// Show package details (pacman -Qi/Si)
    #[command()]
    Info {
        /// Package names (or repo/package)
        packages: Vec<String>,
    },

    /// Search package names and descriptions (pacman -Ss)
    #[command()]
    Search {
        /// Match only package names
        #[arg(short, long)]
        names: bool,

        /// Show only installed packages
        #[arg(short, long)]
        installed: bool,

        /// Search terms (case-insensitive substring matching)
        terms: Vec<String>,
    },

    /// List packages (pacman -Qe/Q/Qu/Qdt/Qm)
    #[command()]
    List {
        /// Include dependency packages
        #[arg(short, long)]
        installed: bool,

        /// Show only upgradable packages
        #[arg(short, long, conflicts_with_all = ["installed", "orphans", "foreign"])]
        upgradable: bool,

        /// Show only orphaned packages (pacman -Qdt)
        #[arg(short, long, conflicts_with_all = ["installed", "upgradable", "foreign"])]
        orphans: bool,

        /// Show only foreign packages not in any sync repo (pacman -Qm)
        #[arg(short, long, conflicts_with_all = ["installed", "upgradable", "orphans"])]
        foreign: bool,

        /// Package patterns to filter
        packages: Vec<String>,
    },

    /// Find which installed package owns a file (pacman -Qo)
    #[command()]
    Owns {
        /// File paths or binary names on PATH
        paths: Vec<String>,
    },

    /// List files owned by installed packages (pacman -Ql)
    #[command()]
    Files {
        /// Installed package names
        packages: Vec<String>,
    },

    /// Change the install reason of installed packages (pacman -D)
    #[command()]
    Mark {
        /// Mark packages as explicitly installed
        #[arg(long, conflicts_with = "asdeps")]
        asexplicit: bool,

        /// Mark packages as installed as dependencies
        #[arg(long, conflicts_with = "asexplicit")]
        asdeps: bool,

        /// Installed package names
        packages: Vec<String>,
    },

    /// Clear package cache
    #[command()]
    Clean {
        /// Also clean unused sync databases
        #[arg(long)]
        all: bool,

        /// Assume yes to all prompts
        #[arg(short = 'y', long = "assume-yes")]
        assume_yes: bool,
    },

    /// View, inspect, undo, or redo transaction history
    #[command()]
    History {
        /// Show full details for a specific transaction
        #[arg(short, long)]
        id: Option<String>,

        #[command(subcommand)]
        action: Option<HistoryAction>,
    },

    /// Benchmark and write the fastest Arch mirrors
    #[command()]
    Fetch {
        /// Filter mirrors by ISO country code (e.g. US, DE, JP)
        #[arg(short, long, value_delimiter = ',')]
        country: Vec<String>,

        /// Number of fastest mirrors to select (default: 5)
        #[arg(short = 'n', long)]
        count: Option<usize>,

        /// Include HTTP mirrors in addition to HTTPS
        #[arg(long)]
        http: bool,

        /// Benchmark mirrors worldwide instead of prioritizing local region
        #[arg(long)]
        global: bool,

        /// Automatically write the fastest mirrors without prompting
        #[arg(long)]
        auto: bool,

        /// Rank and display mirrors without writing /etc/pacman.d/mirrorlist
        #[arg(long)]
        dry_run: bool,
    },

    /// I beg, pls meow
    #[command()]
    Meow,
}
