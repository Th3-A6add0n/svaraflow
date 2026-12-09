//! SvaraFlow desktop shell: Tauri setup, settings storage and commands.
//!
//! The shell is deliberately thin. Product logic lives in the core crates;
//! this crate owns the window, the per-user settings file and the command
//! boundary between the UI and Rust.

#![deny(missing_docs)]

mod commands;
mod settings;

use tauri::Manager;

use commands::AppState;

/// Starts the Tauri application.
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            app.manage(AppState {
                settings_path: config_dir.join("settings.json"),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings_load,
            commands::settings_save,
            commands::settings_reset,
            commands::app_info,
            commands::configured_backend,
            commands::analyze_silence_file,
            commands::waveform_file,
            commands::flow_transcript,
            commands::validate_transcript,
            commands::export_srt,
            commands::import_srt,
            commands::bundled_presets,
            commands::file_exists,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run SvaraFlow");
}
