//! SvaraFlow desktop shell: Tauri setup, settings storage, bridge server and
//! commands.
//!
//! The shell is deliberately thin. Product logic lives in the core crates;
//! this crate owns the window, the per-user settings file, the loopback bridge
//! server and the command boundary between the UI and Rust.

#![deny(missing_docs)]

mod commands;
mod demo;
mod editor;
mod fsutil;
mod host;
mod models;
mod playback;
mod presets;
mod runs;
mod settings;
mod transcribe;
mod transcripts;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tauri::{Emitter, Manager};

use commands::AppState;

/// The mock host installer is a development aid and never exists in a release
/// build; T7 replaces it with the real per-user installer.
#[cfg(debug_assertions)]
fn dev_installer() -> Option<Arc<core_host::MockInstaller>> {
    Some(Arc::new(core_host::MockInstaller::new()))
}

/// Release builds have no mock installer.
#[cfg(not(debug_assertions))]
fn dev_installer() -> Option<Arc<core_host::MockInstaller>> {
    None
}

/// Release builds use the real per-user CEP installer on Windows and macOS.
#[cfg(not(debug_assertions))]
fn release_installer(app: &tauri::App) -> Option<Arc<dyn core_host::HostInstaller>> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        let resource_dir = app.path().resource_dir().ok();
        let candidates = [
            resource_dir
                .as_ref()
                .map(|dir| dir.join("bridges").join("premiere-cep")),
            resource_dir
                .as_ref()
                .map(|dir| dir.join("_up_").join("bridges").join("premiere-cep")),
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bridges/premiere-cep")),
        ];
        let source = candidates
            .into_iter()
            .flatten()
            .find(|path| path.is_dir())
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bridges/premiere-cep")
            });
        Some(Arc::new(core_host::SystemInstaller::new(source)))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = app;
        None
    }
}

/// The demo host answers only when `SVARAFLOW_DEMO_AUDIO` points at a file and
/// the build is a development build.
#[cfg(debug_assertions)]
fn dev_demo() -> Option<Arc<demo::DemoHost>> {
    demo::DemoHost::from_env()
}

/// Release builds have no demo host.
#[cfg(not(debug_assertions))]
fn dev_demo() -> Option<Arc<demo::DemoHost>> {
    None
}

/// Starts the Tauri application.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let bridge = tauri::async_runtime::block_on(core_host::BridgeServer::start(
                config_dir.join("bridge.json"),
            ))
            .ok()
            .map(Arc::new);
            if let Some(server) = bridge.clone() {
                let app_handle = app.handle().clone();
                let mut events = server.events();
                tauri::async_runtime::spawn(async move {
                    while let Ok(event) = events.recv().await {
                        let _ = app_handle.emit("bridge-event", &event);
                    }
                });
            }
            #[cfg(debug_assertions)]
            let data_override = std::env::var_os("SVARA_DATA").map(PathBuf::from);
            #[cfg(not(debug_assertions))]
            let data_override: Option<PathBuf> = None;
            #[cfg(debug_assertions)]
            let dev_data =
                Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../svara-data"));
            #[cfg(not(debug_assertions))]
            let dev_data: Option<PathBuf> = None;
            let models_dir = models::resolve_models_dir(
                &data_dir,
                data_override.as_deref(),
                dev_data.as_deref(),
            );
            let model_catalog = models::catalog()?;
            #[cfg(debug_assertions)]
            let installer: Option<Arc<dyn core_host::HostInstaller>> =
                dev_installer().map(|mock| mock as Arc<dyn core_host::HostInstaller>);
            #[cfg(not(debug_assertions))]
            let installer: Option<Arc<dyn core_host::HostInstaller>> = release_installer(app);
            app.manage(AppState {
                settings_path: config_dir.join("settings.json"),
                bridge,
                installer,
                pcm_cache: Arc::new(Mutex::new(HashMap::new())),
                mix_cache: Arc::new(Mutex::new(HashMap::new())),
                models: models::ModelState::new(models_dir, model_catalog),
                transcripts: transcripts::TranscriptStore::new(data_dir.join("transcripts")),
                jobs: Mutex::new(HashMap::new()),
                editor_store: editor::EditorStore::new(),
                presets_dir: data_dir.join("presets"),
                demo: dev_demo(),
                playback_dir: data_dir.join("playback"),
                runs: runs::RunStore::open(&data_dir),
                run_work_dir: data_dir.join("runs-work"),
                run_jobs: Mutex::new(HashMap::new()),
                run_prompts: Mutex::new(HashMap::new()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings_load,
            commands::settings_save,
            commands::settings_reset,
            commands::app_info,
            commands::analyze_silence_file,
            commands::waveform_file,
            commands::waveform_map,
            commands::analyze_silence_map,
            commands::flow_transcript,
            commands::export_srt,
            commands::import_srt,
            commands::bundled_presets,
            commands::startup_ready,
            models::list_packs,
            models::installed_packs,
            models::download_pack,
            models::cancel_pack_download,
            models::verify_pack,
            models::delete_pack,
            transcribe::transcribe_file,
            transcribe::cancel_transcribe,
            transcripts::list_transcripts,
            transcripts::open_transcript,
            transcripts::save_transcript,
            transcripts::rename_transcript,
            transcripts::delete_transcript,
            editor::editor_open,
            editor::editor_apply,
            editor::editor_close,
            presets::preset_user_load,
            presets::preset_user_save,
            presets::preset_import,
            presets::preset_export,
            playback::render_playback,
            host::run_history,
            host::sequence_usage,
            host::silence_memory_check,
            host::silence_run,
            host::cancel_silence_run,
            host::silence_memory_choice,
            host::pending_restore,
            host::dismiss_pending_restore,
            host::detect_hosts,
            host::host_setup_info,
            host::install_premiere_bridge,
            host::uninstall_premiere_bridge,
            host::check_resolve_scripting,
            host::host_connection,
            host::sequence_get,
            host::scope_get,
            host::audio_map,
            host::backup_create,
            host::cut_apply,
            host::restore_backup,
            host::captions_apply,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run SvaraFlow");
}

#[cfg(test)]
#[path = "../../../tests/app/build_tests.rs"]
mod build_tests;
