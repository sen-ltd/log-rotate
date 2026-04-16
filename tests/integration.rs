//! End-to-end CLI tests. Each test builds a tempdir, runs the real
//! binary with `assert_cmd`, and inspects the resulting files.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::io::Write;
use std::path::Path;

fn bin() -> Command {
    Command::cargo_bin("log-rotate").expect("binary")
}

/// Create a log file at `path` with `size` bytes of 'a'.
fn make_log(path: &Path, size: usize) {
    let mut f = fs::File::create(path).unwrap();
    let chunk = vec![b'a'; 4096];
    let mut remaining = size;
    while remaining > 0 {
        let n = remaining.min(chunk.len());
        f.write_all(&chunk[..n]).unwrap();
        remaining -= n;
    }
}

#[test]
fn help_runs() {
    bin()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("log-rotate"));
}

#[test]
fn missing_log_is_noop_success() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("missing.log");
    bin()
        .args(["--max-size", "1K"])
        .arg(&log)
        .assert()
        .success()
        .stderr(predicate::str::contains("no-op"));
}

#[test]
fn missing_log_exit_on_noop_yields_three() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("missing.log");
    bin()
        .args(["--max-size", "1K", "--exit-on-noop"])
        .arg(&log)
        .assert()
        .code(3);
}

#[test]
fn under_threshold_is_noop() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 100);
    bin()
        .args(["--max-size", "10K"])
        .arg(&log)
        .assert()
        .success()
        .stderr(predicate::str::contains("below thresholds"));
    // File untouched.
    assert_eq!(fs::metadata(&log).unwrap().len(), 100);
}

#[test]
fn over_threshold_rotates_and_gzips() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 8192);

    bin()
        .args(["--max-size", "1K", "--keep", "3"])
        .arg(&log)
        .assert()
        .success();

    // Original is now empty.
    assert_eq!(fs::metadata(&log).unwrap().len(), 0);
    // .1.gz exists and is non-empty.
    let gz = dir.path().join("app.log.1.gz");
    assert!(gz.exists(), "expected {} to exist", gz.display());
    assert!(fs::metadata(&gz).unwrap().len() > 0);
    // Uncompressed staging file was cleaned up.
    assert!(!dir.path().join("app.log.1").exists());
}

#[test]
fn dry_run_does_not_touch_filesystem() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 8192);

    bin()
        .args(["--max-size", "1K", "--dry-run"])
        .arg(&log)
        .assert()
        .success()
        .stderr(predicate::str::contains("dry-run"));

    // Original still at original size.
    assert_eq!(fs::metadata(&log).unwrap().len(), 8192);
    assert!(!dir.path().join("app.log.1.gz").exists());
}

#[test]
fn bump_cascade_three_generations() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");

    // Seed two historical gzipped copies.
    fs::write(dir.path().join("app.log.1.gz"), b"first").unwrap();
    fs::write(dir.path().join("app.log.2.gz"), b"second").unwrap();

    make_log(&log, 4096);
    bin()
        .args(["--max-size", "1K", "--keep", "5"])
        .arg(&log)
        .assert()
        .success();

    assert!(dir.path().join("app.log.1.gz").exists());
    assert_eq!(
        fs::read(dir.path().join("app.log.2.gz")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read(dir.path().join("app.log.3.gz")).unwrap(),
        b"second"
    );
}

#[test]
fn keep_prunes_beyond_limit() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");

    // Seed 4 generations.
    for n in 1..=4 {
        fs::write(
            dir.path().join(format!("app.log.{n}.gz")),
            format!("gen{n}"),
        )
        .unwrap();
    }
    make_log(&log, 4096);

    bin()
        .args(["--max-size", "1K", "--keep", "3"])
        .arg(&log)
        .assert()
        .success();

    // After rotation the indices should be 1..=3 only.
    assert!(dir.path().join("app.log.1.gz").exists());
    assert!(dir.path().join("app.log.2.gz").exists());
    assert!(dir.path().join("app.log.3.gz").exists());
    assert!(!dir.path().join("app.log.4.gz").exists());
    assert!(!dir.path().join("app.log.5.gz").exists());
}

#[test]
fn force_rotates_even_when_under_threshold() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 50);

    bin()
        .args(["--max-size", "1G", "--force"])
        .arg(&log)
        .assert()
        .success();

    assert!(dir.path().join("app.log.1.gz").exists());
    assert_eq!(fs::metadata(&log).unwrap().len(), 0);
}

#[test]
fn no_knobs_is_error() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 10);

    bin()
        .arg(&log)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("need at least one of"));
}

#[test]
fn bad_size_suffix_errors() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 10);
    bin()
        .args(["--max-size", "10Q"])
        .arg(&log)
        .assert()
        .code(2);
}

#[test]
fn bad_duration_suffix_errors() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 10);
    bin()
        .args(["--max-age", "5y"])
        .arg(&log)
        .assert()
        .code(2);
}

#[test]
fn directory_target_errors() {
    let dir = tempfile::tempdir().unwrap();
    bin()
        .args(["--max-size", "1K"])
        .arg(dir.path())
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not a regular file"));
}

#[test]
fn gz_output_is_valid_gzip_magic() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 4096);

    bin()
        .args(["--max-size", "1K"])
        .arg(&log)
        .assert()
        .success();

    let bytes = fs::read(dir.path().join("app.log.1.gz")).unwrap();
    assert!(bytes.len() > 2, "gzip output should not be empty");
    // RFC 1952: gzip files start with 0x1f 0x8b.
    assert_eq!(bytes[0], 0x1f);
    assert_eq!(bytes[1], 0x8b);
}

#[test]
fn keep_one_keeps_only_latest() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");

    fs::write(dir.path().join("app.log.1.gz"), b"old").unwrap();
    make_log(&log, 4096);

    bin()
        .args(["--max-size", "1K", "--keep", "1"])
        .arg(&log)
        .assert()
        .success();

    assert!(dir.path().join("app.log.1.gz").exists());
    assert!(!dir.path().join("app.log.2.gz").exists());
}

#[test]
fn plain_byte_threshold_works() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    make_log(&log, 200);

    bin()
        .args(["--max-size", "100"])
        .arg(&log)
        .assert()
        .success();

    assert!(dir.path().join("app.log.1.gz").exists());
}
