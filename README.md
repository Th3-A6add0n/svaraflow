# SvaraFlow

Work-in-progress desktop tool that removes silences and builds word-by-word
captions directly on the timeline in Adobe Premiere Pro and DaVinci Resolve.
Everything runs locally: no accounts and no telemetry. Network use is limited
to model downloads and an update check that asks first.

Status: under development. The repository contains the core crates, the Tauri 2
shell, the React UI scaffold and the public tests. There is no installable
release yet.

## Build

Prerequisites: Rust (stable), Node.js 20.19 or newer, CMake and a C/C++
toolchain (the speech engine builds whisper.cpp at compile time), and the
platform dependencies required by Tauri 2.

```sh
cargo build --workspace
npm ci
npm run build
cargo build --manifest-path app/src-tauri/Cargo.toml
```

The Tauri shell embeds the built UI, so build the UI before the shell.

## Tests

```sh
cargo test --workspace
cargo test --manifest-path tests/Cargo.toml
python -m pytest tests/tools -q
npm test --workspace @svaraflow/ui
```

CI runs on pull requests and manual dispatch only, on GitHub-hosted Ubuntu,
Windows and macOS runners.

## Licence

MIT, see `LICENSE`. The branding files in `assets/branding/` are reserved and
are not covered by the MIT licence unless the author decides otherwise. See
`NOTICE.md` for third-party attributions.
