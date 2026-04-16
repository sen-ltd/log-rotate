//! log-rotate entry point.
//!
//! Every filesystem syscall in this crate lives in this file. The
//! library modules are pure so they're easy to test; `main.rs` is
//! where bytes actually move.

use clap::Parser;
use flate2::write::GzEncoder;
use flate2::Compression;
use log_rotate::{
    cli::Args, parse_duration, parse_size, prune_plan, rotate_plan, should_rotate, Action,
};
use std::error::Error;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

// ─── ANSI (hand-rolled, no termcolor dep) ──────────────────────────
const DIM: &str = "\x1b[2m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RESET: &str = "\x1b[0m";

fn main() -> ExitCode {
    let args = Args::parse();
    match run(args) {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(io::stderr(), "log-rotate: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Args) -> Result<ExitCode, Box<dyn Error>> {
    // ── Validate config ──
    if args.max_size.is_none() && args.max_age.is_none() && !args.force {
        return Err("need at least one of --max-size, --max-age, or --force".into());
    }
    let max_size = args.max_size.as_deref().map(parse_size).transpose()?;
    let max_age = args.max_age.as_deref().map(parse_duration).transpose()?;

    // ── Stat the live log ──
    let meta = match fs::metadata(&args.log) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Nothing to rotate. Not an error — cron will call us
            // every minute whether or not the service has logged.
            return Ok(noop(&args, "log file does not exist"));
        }
        Err(e) => return Err(format!("stat {}: {e}", args.log.display()).into()),
    };
    if !meta.is_file() {
        return Err(format!("not a regular file: {}", args.log.display()).into());
    }
    let size = meta.len();
    let age = file_age_secs(&meta);

    // ── Decide ──
    let needs = args.force || should_rotate(size, age, max_size, max_age);
    if !needs {
        return Ok(noop(
            &args,
            &format!("below thresholds (size={size}B age={age}s)"),
        ));
    }

    // ── Plan ──
    let existing = discover_rotated(&args.log)?;
    let mut plan = rotate_plan(&args.log, existing);

    // After the cascade, slots 1..=old_max+1 are occupied. Prune any
    // that sit beyond --keep.
    // We reconstruct the post-rotate index set from the plan itself.
    let post_indices = post_rotate_indices(&plan);
    plan.extend(prune_plan(&args.log, &post_indices, args.keep));

    // ── Execute ──
    let use_color = io::stderr().is_terminal();
    if args.dry_run {
        print_plan(&plan, use_color, true)?;
        return Ok(ExitCode::SUCCESS);
    }

    for action in &plan {
        if use_color {
            eprintln!("{GREEN}>{RESET} {}", action.describe());
        } else {
            eprintln!("> {}", action.describe());
        }
        execute(action)?;
    }

    Ok(ExitCode::SUCCESS)
}

// ─── Filesystem helpers ────────────────────────────────────────────

/// Return the set of rotated indices present on disk.
///
/// We look for siblings of the live log that match `<name>.<N>.gz`
/// where `<N>` is a positive integer. Anything else is left alone.
fn discover_rotated(log: &Path) -> Result<Vec<u32>, Box<dyn Error>> {
    let dir = log.parent().unwrap_or(Path::new("."));
    let file_name = log
        .file_name()
        .ok_or("log path has no file name")?
        .to_string_lossy()
        .into_owned();
    let prefix = format!("{file_name}.");
    let mut out = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let Some(num_str) = rest.strip_suffix(".gz") else {
            continue;
        };
        if let Ok(n) = num_str.parse::<u32>() {
            out.push(n);
        }
    }
    out.sort_unstable();
    Ok(out)
}

/// Given the rotate plan, work out which `.N.gz` files will exist on
/// disk after it has been applied. This is just: every rename target
/// ending in `.gz`, plus `1` (the gzip action's target).
fn post_rotate_indices(plan: &[Action]) -> Vec<u32> {
    let mut out = Vec::new();
    for action in plan {
        match action {
            Action::Rename { to, .. } => {
                if let Some(n) = parse_rotated_index(to) {
                    out.push(n);
                }
            }
            Action::Gzip { dst, .. } => {
                if let Some(n) = parse_rotated_index(dst) {
                    out.push(n);
                }
            }
            _ => {}
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Extract the rotated index from a path like `app.log.3.gz`.
fn parse_rotated_index(p: &Path) -> Option<u32> {
    let name = p.file_name()?.to_string_lossy().into_owned();
    let rest = name.strip_suffix(".gz")?;
    let dot = rest.rfind('.')?;
    rest[dot + 1..].parse().ok()
}

fn file_age_secs(meta: &fs::Metadata) -> u64 {
    let mtime = match meta.modified() {
        Ok(t) => t,
        Err(_) => return 0,
    };
    let mtime_epoch = mtime
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    now.saturating_sub(mtime_epoch)
}

fn execute(action: &Action) -> io::Result<()> {
    match action {
        Action::Rename { from, to } => fs::rename(from, to),
        Action::Gzip { src, dst } => gzip_file(src, dst),
        Action::Delete { path } => fs::remove_file(path),
        Action::Truncate { path } => {
            // Create-or-truncate. If the file doesn't exist (it won't,
            // we just renamed it away), this creates an empty one with
            // mode 644; readers with open fds keep writing to the old
            // inode, which is now the .1 we just gzipped.
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(path)?;
            Ok(())
        }
    }
}

/// Stream-gzip a file and remove the source.
fn gzip_file(src: &Path, dst: &Path) -> io::Result<()> {
    let mut input = File::open(src)?;
    let output = File::create(dst)?;
    let mut encoder = GzEncoder::new(output, Compression::default());
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        encoder.write_all(&buf[..n])?;
    }
    encoder.finish()?;
    drop(input);
    fs::remove_file(src)?;
    Ok(())
}

// ─── Output ────────────────────────────────────────────────────────

fn print_plan(plan: &[Action], use_color: bool, dry: bool) -> io::Result<()> {
    let tag = if dry { "[dry-run]" } else { "[plan]" };
    let stderr = io::stderr();
    let mut lock = stderr.lock();
    if plan.is_empty() {
        if use_color {
            writeln!(lock, "{DIM}{tag} nothing to do{RESET}")?;
        } else {
            writeln!(lock, "{tag} nothing to do")?;
        }
        return Ok(());
    }
    for a in plan {
        if use_color {
            writeln!(lock, "{YELLOW}{tag}{RESET} {}", a.describe())?;
        } else {
            writeln!(lock, "{tag} {}", a.describe())?;
        }
    }
    Ok(())
}

fn noop(args: &Args, why: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "log-rotate: no-op ({why})");
    if args.exit_on_noop {
        ExitCode::from(3)
    } else {
        ExitCode::SUCCESS
    }
}

// ─── Unit tests for the main-side helpers that don't touch FS ─────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rotated_index_basic() {
        assert_eq!(
            parse_rotated_index(Path::new("app.log.3.gz")),
            Some(3)
        );
        assert_eq!(
            parse_rotated_index(Path::new("/var/log/app.log.10.gz")),
            Some(10)
        );
    }

    #[test]
    fn parse_rotated_index_rejects_nonnumeric() {
        assert_eq!(parse_rotated_index(Path::new("app.log.gz")), None);
        assert_eq!(parse_rotated_index(Path::new("app.log.x.gz")), None);
        assert_eq!(parse_rotated_index(Path::new("app.log")), None);
    }

    #[test]
    fn post_rotate_indices_empty_plan() {
        let out = post_rotate_indices(&[]);
        assert!(out.is_empty());
    }

    #[test]
    fn post_rotate_indices_from_cascade() {
        // Simulate a 3-file cascade.
        let p = Path::new("app.log");
        let plan = log_rotate::rotate_plan(p, vec![1, 2, 3]);
        let idx = post_rotate_indices(&plan);
        // We expect {2, 3, 4} from the renames plus {1} from the
        // gzip — i.e. {1, 2, 3, 4}.
        assert_eq!(idx, vec![1, 2, 3, 4]);
    }
}
