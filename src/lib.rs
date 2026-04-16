//! log-rotate: pure, testable core.
//!
//! The library exposes small functions that take metadata and return a
//! plan (a list of [`Action`]s). `main.rs` is the only place that hits
//! the filesystem. This split is the whole reason the test suite is
//! cheap to write.
//!
//! Rotation model — same as `logrotate`, `savelog`, and every other
//! Unix log rotator since the 80s:
//!
//! ```text
//!   log        → log.1.gz
//!   log.1.gz   → log.2.gz
//!   log.2.gz   → log.3.gz
//!   log.N.gz   → deleted (if N > keep)
//! ```
//!
//! A rotation is triggered when the live log file exceeds `--max-size`
//! OR is older than `--max-age`. The first rotated file is written
//! uncompressed by the OS-level rename, then gzipped in place. All
//! prior `.N.gz` files are bumped by 1.
//!
//! The caller drives this: call [`should_rotate`] to decide, then
//! [`rotate_plan`] to get the ordered list of moves, then
//! [`prune_plan`] to drop anything beyond `keep`.

pub mod cli;
pub mod plan;
pub mod size;
pub mod duration;

pub use cli::Args;
pub use plan::{Action, rotate_plan, prune_plan, should_rotate};
pub use size::parse_size;
pub use duration::parse_duration;
