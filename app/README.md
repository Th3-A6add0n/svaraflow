# App

Tauri 2 desktop shell (`src-tauri/`) and the React + TypeScript UI (`ui/`).

- UI build: `npm run build` from the repository root.
- Shell build: `cargo build --manifest-path app/src-tauri/Cargo.toml` after the
  UI build. The shell embeds `ui/dist` at compile time.
- UI development server: `npm run dev` (port 1420).

Installer bundling stays disabled until branding assets and packaging are added.
