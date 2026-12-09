//! Tests for the shared atomic writer.

use super::*;

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-fsutil-{name}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn temp_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.contains(".tmp-"))
                .unwrap_or(false)
        })
        .collect()
}

#[test]
fn writes_and_overwrites_without_leaving_temporaries() {
    let dir = temp_dir("write");
    let path = dir.join("document.json");
    write_atomic(&path, b"first").expect("first write");
    assert_eq!(fs::read(&path).expect("read"), b"first");
    write_atomic(&path, b"second").expect("overwrite");
    assert_eq!(fs::read(&path).expect("read"), b"second");
    assert!(temp_files(&dir).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_failed_rename_removes_the_temporary_file() {
    let dir = temp_dir("cleanup");
    // A directory at the destination makes the rename fail on every platform.
    let target = dir.join("document.json");
    fs::create_dir_all(&target).expect("target dir");
    let error = write_atomic(&target, b"data").expect_err("rename must fail");
    assert!(error.kind() != std::io::ErrorKind::NotFound);
    assert!(temp_files(&dir).is_empty());
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn unix_writes_are_owner_only_after_first_write_and_overwrite() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let path = dir.join("document.json");
    write_atomic(&path, b"first").expect("first write");
    let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    write_atomic(&path, b"second").expect("overwrite");
    let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let _ = fs::remove_dir_all(dir);
}
