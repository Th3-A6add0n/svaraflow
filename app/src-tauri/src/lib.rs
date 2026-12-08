//! SvaraFlow desktop shell: Tauri setup and the window that hosts the UI.
//!
//! The shell is intentionally empty in the scaffold; bridge commands and
//! application state arrive with later features.

/// Starts the Tauri application.
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("failed to run SvaraFlow");
}
