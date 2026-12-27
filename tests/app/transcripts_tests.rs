//! Tests for per-sequence transcript storage.

use super::*;

use std::time::{SystemTime, UNIX_EPOCH};

use core_captions::{Chunk, TranscriptSource, Word};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-transcripts-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn sample(id: &str, name: &str, created_at: &str) -> Transcript {
    Transcript::new(
        id,
        name,
        TranscriptSource::Generated,
        "hinglish",
        "hinglish",
        created_at,
        vec![Chunk::new(
            "chunk-1",
            vec![
                Word::new("aaj", 0, 300, false),
                Word::new("hum", 350, 600, false),
            ],
        )],
    )
}

#[test]
fn saves_lists_and_reads_a_transcript() {
    let dir = temp_dir("round-trip");
    let store = TranscriptStore::new(dir.clone());
    let transcript = sample("t1", "Episode 12", "2026-12-09T00:00:00Z");
    store.save("seq-1", &transcript).expect("save");
    assert_eq!(store.list("seq-1").transcripts, vec![transcript.clone()]);
    assert_eq!(store.get("seq-1", "t1").expect("get"), transcript);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn lists_newest_first() {
    let dir = temp_dir("order");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq-1", &sample("old", "Old", "2026-12-08T00:00:00Z"))
        .expect("old");
    store
        .save("seq-1", &sample("new", "New", "2026-12-09T00:00:00Z"))
        .expect("new");
    let ids: Vec<String> = store
        .list("seq-1")
        .transcripts
        .into_iter()
        .map(|transcript| transcript.id)
        .collect();
    assert_eq!(ids, vec!["new", "old"]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sequences_are_isolated() {
    let dir = temp_dir("sequences");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq-1", &sample("t1", "One", "2026-12-09T00:00:00Z"))
        .expect("one");
    store
        .save("seq-2", &sample("t2", "Two", "2026-12-09T00:00:00Z"))
        .expect("two");
    assert_eq!(store.list("seq-1").transcripts.len(), 1);
    assert_eq!(store.list("seq-2").transcripts.len(), 1);
    assert_eq!(store.list("seq-1").transcripts[0].id, "t1");
    assert_eq!(store.list("seq-2").transcripts[0].id, "t2");
    assert!(store.get("seq-1", "t2").is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn renames_and_deletes() {
    let dir = temp_dir("rename");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq", &sample("t1", "Before", "2026-12-09T00:00:00Z"))
        .expect("save");
    let renamed = store.rename("seq", "t1", "After").expect("rename");
    assert_eq!(renamed.name, "After");
    assert_eq!(store.get("seq", "t1").expect("get").name, "After");
    store.delete("seq", "t1").expect("delete");
    assert!(store.list("seq").transcripts.is_empty());
    assert_eq!(
        store.delete("seq", "t1").expect_err("missing").code,
        "transcript_missing"
    );
    assert_eq!(
        store.rename("seq", "t1", "  ").expect_err("empty").code,
        "transcript_invalid"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn safe_keys_keep_every_file_inside_the_root() {
    let dir = temp_dir("traversal");
    let root = dir.join("transcripts");
    let store = TranscriptStore::new(root.clone());
    store
        .save(
            "../outside",
            &sample("../../escape", "Escape", "2026-12-09T00:00:00Z"),
        )
        .expect("save");
    let key = safe_key("../outside");
    assert!(!key.contains('/') && !key.contains('\\') && !key.contains(".."));
    let transcript = store
        .get("../outside", "../../escape")
        .expect("read sanitised id");
    assert_eq!(transcript.id, "../../escape");
    let files: Vec<PathBuf> = std::fs::read_dir(&root)
        .expect("root")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert_eq!(files.len(), 1);
    assert!(files[0].starts_with(&root));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn skips_corrupt_and_unknown_files() {
    let dir = temp_dir("corrupt");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq", &sample("good", "Good", "2026-12-09T00:00:00Z"))
        .expect("save");
    let sequence = dir.join(safe_key("seq"));
    std::fs::write(sequence.join("broken.json"), "{ not json").expect("broken");
    std::fs::write(sequence.join("notes.txt"), "ignore me").expect("text");
    let list = store.list("seq").transcripts;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "good");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rejects_an_invalid_transcript() {
    let dir = temp_dir("invalid");
    let store = TranscriptStore::new(dir.clone());
    let mut transcript = sample("t1", "Bad", "2026-12-09T00:00:00Z");
    transcript.chunks.push(transcript.chunks[0].clone());
    assert_eq!(
        store.save("seq", &transcript).expect_err("invalid").code,
        "transcript_invalid"
    );
    assert!(store.list("seq").transcripts.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn overwriting_replaces_the_document() {
    let dir = temp_dir("overwrite");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq", &sample("t1", "First", "2026-12-09T00:00:00Z"))
        .expect("first");
    store
        .save("seq", &sample("t1", "Second", "2026-12-09T00:00:00Z"))
        .expect("second");
    assert_eq!(store.list("seq").transcripts.len(), 1);
    assert_eq!(store.get("seq", "t1").expect("get").name, "Second");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn migrates_a_sequence_folder_to_its_restored_id() {
    let dir = temp_dir("migrate");
    let store = TranscriptStore::new(dir.clone());
    store
        .save("seq-old", &sample("t1", "One", "2026-12-09T00:00:00Z"))
        .expect("one");
    store
        .save("seq-old", &sample("t2", "Two", "2026-12-10T00:00:00Z"))
        .expect("two");
    assert!(store
        .migrate_sequence_id("seq-old", "seq-backup")
        .expect("migrate"));
    assert!(store.list("seq-old").transcripts.is_empty());
    let migrated = store.list("seq-backup").transcripts;
    assert_eq!(migrated.len(), 2);
    assert_eq!(store.get("seq-backup", "t1").expect("get").name, "One");
    assert!(!dir.join(safe_key("seq-old")).exists());
    // Repeating the move after success is a no-op.
    assert!(!store
        .migrate_sequence_id("seq-old", "seq-backup")
        .expect("repeat"));
    // New transcripts for the restored id use the new folder.
    store
        .save("seq-backup", &sample("t3", "Three", "2026-12-11T00:00:00Z"))
        .expect("save new");
    assert_eq!(store.list("seq-backup").transcripts.len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sequence_migration_merges_an_existing_destination() {
    let dir = temp_dir("migrate-merge");
    let store = TranscriptStore::new(dir.clone());
    store
        .save(
            "seq-old",
            &sample("old-only", "Old", "2026-12-08T00:00:00Z"),
        )
        .expect("old");
    store
        .save(
            "seq-backup",
            &sample("new-only", "New", "2026-12-09T00:00:00Z"),
        )
        .expect("new");
    assert!(store
        .migrate_sequence_id("seq-old", "seq-backup")
        .expect("merge"));
    let ids: Vec<String> = store
        .list("seq-backup")
        .transcripts
        .into_iter()
        .map(|transcript| transcript.id)
        .collect();
    assert!(ids.contains(&"old-only".to_string()));
    assert!(ids.contains(&"new-only".to_string()));
    assert!(store.list("seq-old").transcripts.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn empty_ids_use_the_default_segment_and_collisions_keep_a_hash() {
    assert_eq!(safe_key(""), "default");
    assert!(!safe_key("///").contains('/'));
    assert_ne!(safe_key("a/b"), safe_key("a_b"));
    assert_ne!(
        safe_key(&format!("{}x", "x".repeat(100))),
        safe_key(&"x".repeat(100))
    );
    assert!(safe_key("CON").starts_with("x-"));
    assert_eq!(safe_key("valid-id_1"), "valid-id_1");
    assert!(safe_key(&"x".repeat(200)).len() <= 100);
}

#[cfg(unix)]
#[test]
fn unix_transcripts_keep_owner_only_mode_after_first_write_and_overwrite() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let store = TranscriptStore::new(dir.clone());
    let transcript = sample("t1", "Take", "2026-12-09T00:00:00Z");
    store.save("seq", &transcript).expect("first write");
    let path = store.transcript_path("seq", "t1");
    let first = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(first, 0o600);
    store.save("seq", &transcript).expect("overwrite");
    let second = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(second, 0o600);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_transcript_id_is_rejected_on_get() {
    let dir = temp_dir("empty-id");
    let store = TranscriptStore::new(dir.clone());
    assert_eq!(
        store.get("seq", "  ").expect_err("empty id").code,
        "transcript_invalid"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn list_reports_skipped_and_unreadable_folders() {
    let dir = temp_dir("list-report");
    let store = TranscriptStore::new(dir.clone());
    let transcript = sample("good", "Good", "2026-12-09T00:00:00Z");
    store.save("seq", &transcript).expect("save");
    std::fs::write(dir.join("seq").join("broken.json"), b"{ this is not json").expect("broken");
    let list = store.list("seq");
    assert_eq!(list.transcripts.len(), 1);
    assert_eq!(list.skipped, 1);
    assert!(!list.unreadable);

    std::fs::write(dir.join("blocked"), b"not a folder").expect("blocked");
    let blocked = store.list("blocked");
    assert!(blocked.unreadable);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn safe_keys_are_idempotent() {
    let samples = [
        "valid-id_1",
        "a/b",
        "CON",
        "CON.txt",
        &"x".repeat(200),
        "  ",
        "Ünïcode name",
    ];
    for value in samples {
        let first = safe_key(value);
        assert_eq!(safe_key(&first), first, "{value:?}");
        assert!(first.len() <= 100);
    }
}
