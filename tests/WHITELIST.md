# Test hook whitelist

Rule (04_REPO_LAYOUT section 3): every public test lives in a crate under
`tests/` and uses only public APIs. A shipping module whose private logic
cannot reasonably be tested from outside may carry exactly one compiled-out
hook, `#[cfg(test)] #[path = "../../../tests/<name>.rs"] mod tests;`, and each
use must be listed in the table below with a reason.

`tools/check_layout.py` fails CI if a `#[cfg(test)]` appears in a shipping
folder and is not on this list, or if a whitelisted file does not point its
`#[path]` into `tests/`. `#[test]` is never allowed in a shipping folder.

## Allowed hooks

| File | Reason |
|---|---|
| `app/src-tauri/src/settings.rs` | Tests the per-user settings JSON, atomic write and schema migration through the private module. |
| `app/src-tauri/src/models.rs` | Tests the catalog, model-folder resolver, local-server download, checksum, cancellation and installed state through the private module. |
| `app/src-tauri/src/transcripts.rs` | Tests per-sequence transcript storage, sanitised ids, atomic overwrite, ordering and corrupt-file handling through the private module. |
| `app/src-tauri/src/transcribe.rs` | Tests pack selection, break-rule loading, progress mapping, pipeline error mapping and the ignored local model run through the private module. |
| `app/src-tauri/src/editor.rs` | Tests the core-backed editor command mapping, undo/redo, text tools, command JSON shape and the ignored 7,500-word latency budget through the private module. |
| `app/src-tauri/src/presets.rs` | Tests preset bundle validation, empty bundles, storage round trip, import/export and error codes through the private module. |
| `app/src-tauri/src/demo.rs` | Tests the optional demo host sequence, scope, audio map, backups, run history and date formatting through the private module. |
| `app/src-tauri/src/playback.rs` | Tests WAV encoding, preview rendering, the empty-map error and the ignored real-audio equality check through the private module. |
| `app/src-tauri/src/fsutil.rs` | Tests the shared atomic writer, unique temporary names, cleanup after a failed rename and Unix 0600 modes through the private module. |
| `app/src-tauri/src/lib.rs` | Tests that development-only host wiring (mock installer, demo host) is absent from release builds. |
| `app/src-tauri/src/commands.rs` | Tests the cached mix path, source metadata invalidation and the waveform peak budget through the private module. |
| `app/src-tauri/src/host.rs` | Tests the pre-cut memory projection against the 60% host-RAM warning threshold through the private helper. |
| `app/src-tauri/src/runs.rs` | Tests persistent run history and the crash-recovery run journal through the private store. |
