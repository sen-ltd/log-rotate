//! Pure planning logic. No filesystem calls.
//!
//! The three functions here are the heart of the crate:
//!
//! - [`should_rotate`] — given the live log's size and age, decide
//!   whether a rotation is due.
//! - [`rotate_plan`] — given the set of already-rotated files, return
//!   the ordered sequence of moves/gzips needed to open a new slot
//!   at index 1.
//! - [`prune_plan`] — given the same set, return the list of files
//!   that are beyond the retention window.
//!
//! Because these take plain data (u64 sizes, Vec<u32> indices) and
//! return plain data ([`Action`]), the tests don't need tempdirs.

use std::path::PathBuf;

/// One step in a rotation plan. The executor (in `main.rs`) walks
/// the `Vec<Action>` in order and performs each step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Rename `from` to `to`. Used to bump `log.N.gz → log.(N+1).gz`.
    Rename { from: PathBuf, to: PathBuf },
    /// Read `src`, gzip-encode into `dst`, delete `src`. Used to
    /// compress the freshly-moved `log.1` into `log.1.gz`.
    Gzip { src: PathBuf, dst: PathBuf },
    /// Delete a file that's beyond the retention window.
    Delete { path: PathBuf },
    /// Truncate the live log file to zero bytes. Done after the
    /// rename/copy dance so readers with open fds see a clean slate.
    Truncate { path: PathBuf },
}

impl Action {
    /// Human-readable form for `--dry-run` and verbose logging.
    pub fn describe(&self) -> String {
        match self {
            Action::Rename { from, to } => {
                format!("rename {} -> {}", from.display(), to.display())
            }
            Action::Gzip { src, dst } => {
                format!("gzip   {} -> {}", src.display(), dst.display())
            }
            Action::Delete { path } => {
                format!("delete {}", path.display())
            }
            Action::Truncate { path } => {
                format!("truncate {}", path.display())
            }
        }
    }
}

/// Decide whether the live log should be rotated.
///
/// Either condition triggers rotation (logrotate-compatible OR):
/// - current size exceeds `max_size` (if set)
/// - current age in seconds exceeds `max_age` (if set)
///
/// If neither knob is set, nothing ever rotates — that's a config
/// error the CLI layer catches, but the core function stays honest
/// and just returns false.
pub fn should_rotate(
    current_size: u64,
    age_secs: u64,
    max_size: Option<u64>,
    max_age: Option<u64>,
) -> bool {
    if let Some(ms) = max_size {
        if current_size > ms {
            return true;
        }
    }
    if let Some(ma) = max_age {
        if age_secs > ma {
            return true;
        }
    }
    false
}

/// Build the rename/gzip sequence needed to open a fresh slot at
/// `log.1.gz`.
///
/// `existing` is the sorted list of rotated indices that already
/// exist on disk (e.g. `[1, 2, 3]` means `log.1.gz`, `log.2.gz`,
/// `log.3.gz` are all present).
///
/// The returned actions are in execution order:
/// 1. Bump every existing `log.N.gz` to `log.(N+1).gz`, highest
///    index first (otherwise we'd stomp).
/// 2. Rename the live `log` to `log.1`.
/// 3. Gzip `log.1` into `log.1.gz`.
/// 4. Truncate the live `log` (readers with open fds keep writing).
pub fn rotate_plan(
    log_path: &std::path::Path,
    mut existing: Vec<u32>,
) -> Vec<Action> {
    existing.sort_unstable();
    existing.dedup();

    let mut actions = Vec::new();
    let base = log_path.to_path_buf();

    // Step 1: bump existing, highest-first.
    for &n in existing.iter().rev() {
        let from = sibling(&base, &format!("{}.gz", n));
        let to = sibling(&base, &format!("{}.gz", n + 1));
        actions.push(Action::Rename { from, to });
    }

    // Step 2: live → .1 (uncompressed, to be gzipped next).
    let staging = sibling(&base, "1");
    actions.push(Action::Rename {
        from: base.clone(),
        to: staging.clone(),
    });

    // Step 3: gzip .1 → .1.gz (and remove .1).
    let gz = sibling(&base, "1.gz");
    actions.push(Action::Gzip {
        src: staging,
        dst: gz,
    });

    // Step 4: make sure the live path exists and is empty.
    actions.push(Action::Truncate { path: base });

    actions
}

/// Work out which rotated files are beyond the retention window.
///
/// `keep` is the maximum index to preserve. Any `log.N.gz` with
/// `N > keep` is scheduled for deletion.
///
/// Call this *after* [`rotate_plan`] has been executed — the indices
/// you pass in should reflect the post-bump state (the 1-based
/// numbering after the rename cascade).
pub fn prune_plan(
    log_path: &std::path::Path,
    existing: &[u32],
    keep: u32,
) -> Vec<Action> {
    let base = log_path.to_path_buf();
    existing
        .iter()
        .filter(|&&n| n > keep)
        .map(|&n| Action::Delete {
            path: sibling(&base, &format!("{}.gz", n)),
        })
        .collect()
}

/// Build a sibling path of the live log by appending `.{suffix}`.
fn sibling(base: &std::path::Path, suffix: &str) -> PathBuf {
    let mut s = base.as_os_str().to_os_string();
    s.push(".");
    s.push(suffix);
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn should_rotate_size_only() {
        assert!(!should_rotate(100, 0, Some(1000), None));
        assert!(!should_rotate(1000, 0, Some(1000), None));
        assert!(should_rotate(1001, 0, Some(1000), None));
    }

    #[test]
    fn should_rotate_age_only() {
        assert!(!should_rotate(0, 100, None, Some(200)));
        assert!(!should_rotate(0, 200, None, Some(200)));
        assert!(should_rotate(0, 201, None, Some(200)));
    }

    #[test]
    fn should_rotate_either_triggers() {
        // Size wins alone.
        assert!(should_rotate(5000, 10, Some(1000), Some(1000)));
        // Age wins alone.
        assert!(should_rotate(10, 5000, Some(1000), Some(1000)));
        // Neither.
        assert!(!should_rotate(10, 10, Some(1000), Some(1000)));
    }

    #[test]
    fn should_rotate_no_knobs_never_true() {
        assert!(!should_rotate(u64::MAX, u64::MAX, None, None));
    }

    #[test]
    fn rotate_plan_empty_history() {
        let p = Path::new("/var/log/app.log");
        let plan = rotate_plan(p, vec![]);

        // 3 actions: rename live→.1, gzip, truncate
        assert_eq!(plan.len(), 3);
        assert!(matches!(&plan[0], Action::Rename { from, to }
            if from == Path::new("/var/log/app.log")
            && to == Path::new("/var/log/app.log.1")));
        assert!(matches!(&plan[1], Action::Gzip { src, dst }
            if src == Path::new("/var/log/app.log.1")
            && dst == Path::new("/var/log/app.log.1.gz")));
        assert!(matches!(&plan[2], Action::Truncate { path }
            if path == Path::new("/var/log/app.log")));
    }

    #[test]
    fn rotate_plan_bumps_highest_first() {
        let p = Path::new("app.log");
        let plan = rotate_plan(p, vec![1, 2, 3]);

        // 3 bumps (highest first) + rename + gzip + truncate
        assert_eq!(plan.len(), 6);
        // First action must bump the highest (3 → 4), not the lowest.
        assert_eq!(
            plan[0],
            Action::Rename {
                from: PathBuf::from("app.log.3.gz"),
                to: PathBuf::from("app.log.4.gz"),
            }
        );
        assert_eq!(
            plan[1],
            Action::Rename {
                from: PathBuf::from("app.log.2.gz"),
                to: PathBuf::from("app.log.3.gz"),
            }
        );
        assert_eq!(
            plan[2],
            Action::Rename {
                from: PathBuf::from("app.log.1.gz"),
                to: PathBuf::from("app.log.2.gz"),
            }
        );
    }

    #[test]
    fn rotate_plan_handles_gaps() {
        // e.g. log.1.gz and log.4.gz exist but log.2/3 were deleted
        let p = Path::new("a");
        let plan = rotate_plan(p, vec![1, 4]);

        assert_eq!(
            plan[0],
            Action::Rename {
                from: PathBuf::from("a.4.gz"),
                to: PathBuf::from("a.5.gz"),
            }
        );
        assert_eq!(
            plan[1],
            Action::Rename {
                from: PathBuf::from("a.1.gz"),
                to: PathBuf::from("a.2.gz"),
            }
        );
    }

    #[test]
    fn rotate_plan_dedups_and_sorts_input() {
        let p = Path::new("x");
        let plan = rotate_plan(p, vec![2, 1, 2, 1]);

        // Only two bumps (2→3 then 1→2), not four.
        let bumps = plan
            .iter()
            .filter(|a| matches!(a, Action::Rename { from, .. }
                if from.extension().and_then(|e| e.to_str()) == Some("gz")))
            .count();
        assert_eq!(bumps, 2);
    }

    #[test]
    fn prune_plan_empty_when_under_keep() {
        let p = Path::new("app.log");
        let plan = prune_plan(p, &[1, 2, 3], 5);
        assert!(plan.is_empty());
    }

    #[test]
    fn prune_plan_deletes_beyond_keep() {
        let p = Path::new("app.log");
        let plan = prune_plan(p, &[1, 2, 3, 4, 5, 6], 3);

        assert_eq!(plan.len(), 3);
        assert_eq!(
            plan[0],
            Action::Delete {
                path: PathBuf::from("app.log.4.gz")
            }
        );
        assert_eq!(
            plan[2],
            Action::Delete {
                path: PathBuf::from("app.log.6.gz")
            }
        );
    }

    #[test]
    fn prune_plan_keep_zero_deletes_all() {
        let p = Path::new("x");
        let plan = prune_plan(p, &[1, 2], 0);
        assert_eq!(plan.len(), 2);
    }

    #[test]
    fn action_describe_is_readable() {
        let a = Action::Rename {
            from: PathBuf::from("a.log"),
            to: PathBuf::from("a.log.1"),
        };
        assert!(a.describe().contains("rename"));
        assert!(a.describe().contains("a.log.1"));
    }

    #[test]
    fn sibling_helper_appends_suffix() {
        assert_eq!(sibling(Path::new("a.log"), "1"), PathBuf::from("a.log.1"));
        assert_eq!(
            sibling(Path::new("/var/log/x.log"), "2.gz"),
            PathBuf::from("/var/log/x.log.2.gz")
        );
    }
}
