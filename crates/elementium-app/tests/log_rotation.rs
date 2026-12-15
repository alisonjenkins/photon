//! Issue #384: the desktop log rolls over by size and keeps a bounded number of old files,
//! so a long-running client cannot fill the disk.
#![cfg(not(target_arch = "wasm32"))]
// A test that cannot set itself up should stop loudly.
#![allow(clippy::expect_used)]

use std::io::Write as _;
use std::path::{Path, PathBuf};

use elementium_app::tracing_setup::log_file::{LogLimits, RotatingLog};

const LIMITS: LogLimits = LogLimits {
    max_bytes: 100,
    kept: 2,
};

fn log_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("logs").join("elementium.log")
}

fn rotated(path: &Path, n: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    PathBuf::from(name)
}

/// One 40-byte line, numbered so the test can tell which file it ended up in.
fn line(n: usize) -> String {
    format!("{n:03} {}\n", "x".repeat(35))
}

fn write_lines(log: &mut RotatingLog, lines: std::ops::Range<usize>) {
    for n in lines {
        log.write_all(line(n).as_bytes()).expect("write");
    }
    log.flush().expect("flush");
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the log file reads back")
}

#[test]
fn a_full_log_moves_to_dot_one_and_a_fresh_file_takes_its_place() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    let mut log = RotatingLog::open(&path, LIMITS).expect("open");

    // Two lines fit in 100 bytes; the third would not, so it starts the next file.
    write_lines(&mut log, 0..3);

    assert_eq!(read(&rotated(&path, 1)), line(0) + line(1).as_str());
    assert_eq!(read(&path), line(2));
}

#[test]
fn files_beyond_the_kept_count_are_removed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    let mut log = RotatingLog::open(&path, LIMITS).expect("open");

    // Five rollovers' worth: only the current file and the two newest old files remain.
    write_lines(&mut log, 0..12);

    assert_eq!(read(&path), line(10) + line(11).as_str());
    assert_eq!(read(&rotated(&path, 1)), line(8) + line(9).as_str());
    assert_eq!(read(&rotated(&path, 2)), line(6) + line(7).as_str());
    assert!(!rotated(&path, 3).exists(), "a third old file was kept");
    let files = std::fs::read_dir(path.parent().expect("parent"))
        .expect("read dir")
        .count();
    assert_eq!(files, 3, "expected the log and two old files");
}

#[test]
fn a_line_longer_than_the_limit_is_written_whole() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    let mut log = RotatingLog::open(&path, LIMITS).expect("open");
    let oversized = format!("{}\n", "y".repeat(250));

    log.write_all(oversized.as_bytes()).expect("write");
    log.flush().expect("flush");

    assert_eq!(read(&path), oversized);
}

#[test]
fn an_existing_log_under_the_limit_is_appended_to() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("test setup");
    std::fs::write(&path, line(0)).expect("test setup");

    let mut log = RotatingLog::open(&path, LIMITS).expect("open");
    write_lines(&mut log, 1..3);

    // The earlier run's line counts towards the limit.
    assert_eq!(read(&rotated(&path, 1)), line(0) + line(1).as_str());
    assert_eq!(read(&path), line(2));
}

#[test]
fn an_oversized_log_from_before_rotation_is_set_aside_not_deleted() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("test setup");
    let old = "z".repeat(1000);
    std::fs::write(&path, &old).expect("test setup");

    let mut log = RotatingLog::open(&path, LIMITS).expect("open");
    // Enough rollovers to prune anything in the numbered set.
    write_lines(&mut log, 0..12);

    let mut aside = path.as_os_str().to_owned();
    aside.push(".unrotated");
    assert_eq!(read(Path::new(&aside)), old, "the old log was lost");
    assert_eq!(read(&path), line(10) + line(11).as_str());
}

#[cfg(unix)]
#[test]
fn rotated_files_stay_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = log_path(&dir);
    let mut log = RotatingLog::open(&path, LIMITS).expect("open");
    write_lines(&mut log, 0..5);

    for file in [path.clone(), rotated(&path, 1), rotated(&path, 2)] {
        let mode = std::fs::metadata(&file)
            .expect("log file missing")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{} was {mode:o}", file.display());
    }
}

#[test]
fn the_default_limits_bound_the_logs_to_a_few_hundred_megabytes() {
    let limits = LogLimits::default();
    let most = limits.max_bytes * (u64::try_from(limits.kept).expect("small") + 1);
    assert!((100 << 20..=400 << 20).contains(&most), "{most} bytes");
}
