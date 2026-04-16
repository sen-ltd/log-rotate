//! CLI surface.
//!
//! Nothing here touches disk. We parse flags into plain `u64` seconds
//! and bytes so the rest of the crate can stay oblivious to clap.

use clap::Parser;
use std::path::PathBuf;

/// A tiny size/time-based log rotator.
#[derive(Debug, Parser)]
#[command(
    name = "log-rotate",
    version,
    about = "Rotate a log file when it exceeds --max-size or --max-age, gzip old copies, prune beyond --keep.",
    long_about = None,
)]
pub struct Args {
    /// Path to the live log file.
    pub log: PathBuf,

    /// Rotate when the log exceeds this size. Accepts suffixes: 10M, 500K, 2G.
    #[arg(long, value_name = "SIZE")]
    pub max_size: Option<String>,

    /// Rotate when the log is older than this. Accepts suffixes: 30m, 2h, 7d, 1w.
    #[arg(long, value_name = "DURATION")]
    pub max_age: Option<String>,

    /// Maximum number of rotated copies to keep (log.1.gz .. log.N.gz).
    #[arg(long, default_value_t = 5, value_name = "N")]
    pub keep: u32,

    /// Print the planned actions without touching the filesystem.
    #[arg(long)]
    pub dry_run: bool,

    /// Rotate even if neither threshold is exceeded. Useful from cron.
    #[arg(long)]
    pub force: bool,

    /// Exit with success if nothing needs rotating (default).
    /// Set this to exit code 3 when no action was taken — handy for
    /// monitoring scripts that want to know whether cron actually
    /// did any work.
    #[arg(long)]
    pub exit_on_noop: bool,
}
