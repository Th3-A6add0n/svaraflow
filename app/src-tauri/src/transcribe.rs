//! Real transcription through the `core-stt` pipeline.
//!
//! The command validates the request, resolves the installed model and VAD
//! files, decodes the media with `core-audio`, runs the guarded pipeline and
//! stores the transcript. Progress is emitted to the UI; cancellation is checked
//! between windows by the pipeline.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use core_audio::{SileroVad, VadSettings};
use core_captions::{BreakRules, FlowSettings, Transcript};
use core_stt::{
    Backend, BackendUsed, DecodeOpts, EngineOptions, LangCode, PipelineResult, PipelineTimings,
    SpeechDetector, SttEngine, SttPack, TranscribeOptions, TranscribeProgress, TranscribeStage,
    WhisperCppEngine,
};

use crate::commands::{audio_error, AppError, AppState};
use crate::models;
use crate::transcripts::{safe_key, TranscriptStore};

/// One transcription request from the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeRequest {
    /// Decoded media file path; empty when a clip map is supplied.
    #[serde(default)]
    pub audio_path: String,
    /// Clip map for the chosen scope. When non-empty, the command mixes it
    /// through `core-audio` instead of decoding `audioPath`.
    #[serde(default)]
    pub clips: Vec<core_audio::ClipSpec>,
    /// Timeline range for the clip map; word timings are offset by its start.
    #[serde(default)]
    pub range: Option<core_audio::Range>,
    /// Product language code, or `auto` for Whisper's detector.
    pub language: String,
    /// Pack id (`hinglish` or `global`).
    pub pack_id: String,
    /// Sequence the transcript belongs to.
    pub sequence_id: String,
    /// Sequence display name, used to name the transcript.
    pub sequence_name: String,
    /// Unique id for this run, used for cancellation.
    pub job_id: String,
    /// ISO-8601 creation time supplied by the UI.
    pub created_at: String,
}

/// Progress payload emitted on `transcribe-progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeProgressInfo {
    /// Job id so concurrent runs can filter their events.
    pub job_id: String,
    /// Stage name the UI translates.
    pub stage: String,
    /// Completed percentage from 0 to 100.
    pub percent: u8,
    /// Human-readable detail line.
    pub message: String,
    /// Estimated remaining time, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta_ms: Option<u64>,
    /// Window counter or other secondary detail.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Backend the model actually loaded; sent once the model is ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
}

/// What a finished run returns to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeOutcome {
    /// The validated transcript, also stored under the sequence.
    pub transcript: Transcript,
    /// Backend the model actually used.
    pub backend: BackendUsed,
    /// Reason the GPU path fell back to the CPU, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_fallback: Option<String>,
    /// Language detected by Whisper, when auto-detection ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detected_language: Option<String>,
    /// True when the UI should ask Hinglish, Hindi, Urdu or English.
    pub language_question: bool,
    /// Windows emptied by the guard because they stayed uncertain.
    pub uncertain_windows: usize,
    /// Windows the packer planned.
    pub windows: usize,
    /// Wall-clock breakdown.
    pub timings: PipelineTimings,
}

/// The pack a request selects. Only the two shipped speech packs exist in
/// T3b; Indic packs arrive in T6.
pub fn pack_for(pack_id: &str, language: &str) -> Result<SttPack, AppError> {
    match pack_id {
        "hinglish" => {
            if language != "hinglish" && language != "auto" {
                return Err(AppError::new(
                    "language_pack_mismatch",
                    format!("the Hinglish pack cannot decode language {language}"),
                ));
            }
            Ok(SttPack::hinglish())
        }
        "global" => Ok(SttPack::global(if language == "auto" {
            None
        } else {
            Some(LangCode::new(language))
        })),
        _ => Err(AppError::new(
            "pack_unsupported",
            format!("pack {pack_id} is not available in this build"),
        )),
    }
}

/// Embedded break rules for the languages shipped or evaluated in T3b.
pub fn break_rules_for(language: &str) -> Result<BreakRules, AppError> {
    let text = match language {
        "hinglish" => include_str!("../../../assets/breakrules/hinglish.json"),
        "hi" => include_str!("../../../assets/breakrules/hi.json"),
        "en" => include_str!("../../../assets/breakrules/en.json"),
        "ar" => include_str!("../../../assets/breakrules/ar.json"),
        "th" => include_str!("../../../assets/breakrules/th.json"),
        "zh" => include_str!("../../../assets/breakrules/zh.json"),
        _ => include_str!("../../../assets/breakrules/default.json"),
    };
    BreakRules::from_json(text).map_err(|error| AppError::new("break_rules", error.to_string()))
}

/// Re-flow a completed auto-detected transcript with the detected language's
/// break rules. The pipeline has to decode before it knows the language, so
/// its first flow uses the default rules; this replaces the chunks once the
/// detector reports a concrete language. Returns true when it re-flowed.
pub fn apply_detected_language(
    transcript: &mut Transcript,
    requested_language: &str,
    language_question: bool,
    detected: Option<&str>,
) -> Result<bool, AppError> {
    if requested_language != "auto" || language_question {
        return Ok(false);
    }
    let Some(detected) = detected else {
        return Ok(false);
    };
    if detected.is_empty() || detected == "auto" || detected == transcript.language {
        return Ok(false);
    }
    let rules = break_rules_for(detected)?;
    let flowed = core_captions::flow(
        &transcript.chunks,
        detected,
        &FlowSettings::default(),
        &rules,
    )
    .map_err(|error| AppError::new("flow_failed", error.to_string()))?;
    transcript.chunks = flowed.chunks;
    transcript.language = detected.to_string();
    Ok(true)
}

fn backend_label(backend: BackendUsed) -> &'static str {
    match backend {
        BackendUsed::Cpu => "cpu",
        BackendUsed::Gpu => "gpu",
    }
}

fn model_path(models_dir: &Path, pack_id: &str) -> Result<PathBuf, AppError> {
    let names = models::known_file_names(pack_id);
    let Some(name) = names.first() else {
        return Err(AppError::new(
            "pack_unsupported",
            format!("pack {pack_id} has no known model file"),
        ));
    };
    let path = models_dir.join(name);
    if !path.is_file() {
        return Err(AppError::new(
            "pack_missing",
            format!("{name} is not installed; download the pack first"),
        ));
    }
    Ok(path)
}

/// Map pipeline progress to the UI payload.
pub fn progress_info(progress: &TranscribeProgress) -> TranscribeProgressInfo {
    let (stage, message) = match progress.stage {
        TranscribeStage::Analyzing => ("analysing", "Finding speech".to_string()),
        TranscribeStage::Decoding => (
            "decoding",
            format!(
                "Decoding windows ({} of {})",
                progress.done_windows, progress.total_windows
            ),
        ),
        TranscribeStage::Flowing => ("chunking", "Breaking lines".to_string()),
        TranscribeStage::Done => ("done", "Finished".to_string()),
    };
    TranscribeProgressInfo {
        job_id: String::new(),
        stage: stage.to_string(),
        percent: progress.percent,
        message,
        eta_ms: progress.eta_ms,
        detail: (progress.stage == TranscribeStage::Decoding).then(|| {
            format!(
                "{} of {} windows",
                progress.done_windows, progress.total_windows
            )
        }),
        backend: None,
    }
}

fn stt_error(error: core_stt::SttError) -> AppError {
    use core_stt::SttError;
    let code = match &error {
        SttError::Cancelled => "transcribe_cancelled",
        SttError::MissingModel(_) | SttError::InvalidModel(_) => "pack_missing",
        SttError::UnsupportedQuantisation(_) | SttError::ModelLoad(_) => "pack_invalid",
        SttError::InvalidAudio(_) | SttError::EmptyAudio | SttError::Audio(_) => "audio_decode",
        SttError::Captions(_) => "transcript_invalid",
        SttError::Decode(_) | SttError::Io(_) | SttError::InvalidOption { .. } => {
            "transcribe_failed"
        }
    };
    AppError::new(code, error.to_string())
}

/// Run the pure pipeline with the same error mapping as the command. Kept
/// generic so tests can supply a fake engine and detector.
pub fn transcribe_audio(
    engine: &dyn SttEngine,
    detector: &dyn SpeechDetector,
    pcm: &[f32],
    pack: &SttPack,
    options: &TranscribeOptions,
    progress: &mut dyn FnMut(TranscribeProgressInfo),
    cancel: impl Fn() -> bool,
) -> Result<PipelineResult, AppError> {
    core_stt::transcribe(
        engine,
        detector,
        pcm,
        pack,
        options,
        |event| progress(progress_info(&event)),
        cancel,
    )
    .map_err(stt_error)
}

/// Mix the request's clip map or decode its single audio path.
///
/// Returns the mono 16 kHz samples and the timeline offset the pipeline's
/// word timings must be shifted by.
pub fn caption_pcm(
    audio_path: &str,
    clips: &[core_audio::ClipSpec],
    range: Option<core_audio::Range>,
) -> Result<(Vec<f32>, u64), AppError> {
    if clips.is_empty() {
        if audio_path.trim().is_empty() {
            return Err(AppError::new("invalid_payload", "audioPath is required"));
        }
        return Ok((
            core_audio::decode_mono_16k(audio_path).map_err(audio_error)?,
            0,
        ));
    }
    let range = range.ok_or_else(|| {
        AppError::new(
            "invalid_payload",
            "a clip map transcription needs a timeline range",
        )
    })?;
    let mixed = core_audio::mix(clips, range).map_err(audio_error)?;
    Ok((mixed.samples, range.start_ms))
}

/// Shift every word and display time by the scope start.
pub fn offset_transcript(transcript: &mut Transcript, offset_ms: u64) {
    if offset_ms == 0 {
        return;
    }
    for chunk in &mut transcript.chunks {
        for word in &mut chunk.words {
            word.start_ms = word.start_ms.saturating_add(offset_ms);
            word.end_ms = word.end_ms.saturating_add(offset_ms);
        }
        if let Some(start) = chunk.display_start_ms {
            chunk.display_start_ms = Some(start.saturating_add(offset_ms));
        }
        if let Some(end) = chunk.display_end_ms {
            chunk.display_end_ms = Some(end.saturating_add(offset_ms));
        }
    }
}

fn verify_installed(models_dir: &Path, pack_id: &str) -> Result<(), AppError> {
    let catalog = models::catalog()?;
    let pack = catalog
        .find(pack_id)
        .ok_or_else(|| AppError::new("pack_unknown", format!("unknown pack {pack_id}")))?;
    models::verify_pack_files(models_dir, pack).map_err(|error| {
        AppError::new(
            error.code,
            format!(
                "the {pack_id} pack is damaged; download it again: {}",
                error.message
            ),
        )
    })
}

/// The command path without Tauri: decode, load the engine and VAD, run the
/// pipeline, store the transcript. Shared by `transcribe_file` and the ignored
/// local model test.
#[allow(clippy::too_many_arguments)]
pub fn transcribe_job(
    request: &TranscribeRequest,
    models_dir: &Path,
    transcripts: &TranscriptStore,
    backend: Backend,
    threads: Option<u16>,
    progress: &mut dyn FnMut(TranscribeProgressInfo),
    cancel: &AtomicBool,
) -> Result<TranscribeOutcome, AppError> {
    if request.audio_path.trim().is_empty() {
        return Err(AppError::new("invalid_payload", "audioPath is required"));
    }
    if request.job_id.trim().is_empty() {
        return Err(AppError::new("invalid_payload", "jobId is required"));
    }
    if request.created_at.trim().is_empty() {
        return Err(AppError::new("invalid_payload", "createdAt is required"));
    }
    let pack = pack_for(&request.pack_id, &request.language)?;
    let rules = break_rules_for(&request.language)?;
    progress(TranscribeProgressInfo {
        job_id: request.job_id.clone(),
        stage: "setup".to_string(),
        percent: 2,
        message: "Checking the installed model".to_string(),
        eta_ms: None,
        detail: None,
        backend: None,
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(AppError::new(
            "transcribe_cancelled",
            "transcription cancelled",
        ));
    }
    let model = model_path(models_dir, &request.pack_id)?;
    let vad_path = models_dir.join("silero_vad_v6.onnx");
    if !vad_path.is_file() {
        return Err(AppError::new(
            "pack_missing",
            "the Silero v6 speech detector is not installed; download it first",
        ));
    }
    verify_installed(models_dir, &request.pack_id)?;
    verify_installed(models_dir, "silero-v6")?;

    let (pcm, offset_ms) = caption_pcm(&request.audio_path, &request.clips, request.range)?;
    progress(TranscribeProgressInfo {
        job_id: request.job_id.clone(),
        stage: "setup".to_string(),
        percent: 4,
        message: "Loading the speech model".to_string(),
        eta_ms: None,
        detail: None,
        backend: None,
    });
    if cancel.load(Ordering::Relaxed) {
        return Err(AppError::new(
            "transcribe_cancelled",
            "transcription cancelled",
        ));
    }
    let detector = SileroVad::new(&vad_path, VadSettings::default())
        .map_err(|error| AppError::new("vad_failed", error.to_string()))?;
    let engine = WhisperCppEngine::new_with_options(
        &model,
        EngineOptions {
            backend,
            ..EngineOptions::default()
        },
    )
    .map_err(stt_error)?;
    let info = engine.model_info().clone();
    progress(TranscribeProgressInfo {
        job_id: request.job_id.clone(),
        stage: "loading".to_string(),
        percent: 6,
        message: format!("Model ready on {}", backend_label(info.backend)),
        eta_ms: None,
        detail: None,
        backend: Some(backend_label(info.backend).to_string()),
    });

    let sequence_name = request.sequence_name.trim();
    let threads = threads.map(|value| value.clamp(1, 64));
    let options = TranscribeOptions {
        decode: DecodeOpts {
            threads,
            ..DecodeOpts::default()
        },
        vad: VadSettings::default(),
        flow: FlowSettings::default(),
        break_rules: rules,
        transcript_id: format!("transcript-{}", safe_key(&request.job_id)),
        transcript_name: if sequence_name.is_empty() {
            "Captions".to_string()
        } else {
            format!("{sequence_name} captions")
        },
        created_at: request.created_at.clone(),
    };

    let job_id = request.job_id.clone();
    let mut wrapped = |mut info: TranscribeProgressInfo| {
        info.job_id = job_id.clone();
        progress(info);
    };
    let result = transcribe_audio(
        &engine,
        &detector,
        &pcm,
        &pack,
        &options,
        &mut wrapped,
        || cancel.load(Ordering::Relaxed),
    )?;
    let mut transcript = result.transcript;
    let detected = result
        .detected_language
        .as_ref()
        .map(|language| language.as_str().to_string());
    let _ = apply_detected_language(
        &mut transcript,
        &request.language,
        result.language_question,
        detected.as_deref(),
    )?;
    offset_transcript(&mut transcript, offset_ms);
    if !result.language_question {
        transcripts.save(&request.sequence_id, &transcript)?;
    }
    Ok(TranscribeOutcome {
        transcript,
        backend: info.backend,
        gpu_fallback: info.gpu_fallback,
        detected_language: result
            .detected_language
            .as_ref()
            .map(|language| language.as_str().to_string()),
        language_question: result.language_question,
        uncertain_windows: result.uncertain_windows,
        windows: result.windows,
        timings: result.timings,
    })
}

/// Transcribe one file and store the result.
#[tauri::command]
pub async fn transcribe_file(
    app: AppHandle,
    state: State<'_, AppState>,
    request: TranscribeRequest,
) -> Result<TranscribeOutcome, AppError> {
    let job_id = request.job_id.clone();
    let load = crate::settings::load(&state.settings_path).map_err(AppError::from)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = state
            .jobs
            .lock()
            .map_err(|_| AppError::new("worker_failed", "the job table is poisoned"))?;
        if jobs.contains_key(&job_id) {
            return Err(AppError::new("job_busy", "that job is already running"));
        }
        jobs.insert(job_id.clone(), cancel.clone());
    }
    let backend = crate::settings::speech_backend(&load.settings);
    let threads = load.settings.compute.threads;
    let models_dir = state.models.models_dir.clone();
    let transcripts = state.transcripts.clone();
    let app_for_worker = app.clone();
    let joined = tauri::async_runtime::spawn_blocking(move || {
        transcribe_job(
            &request,
            &models_dir,
            &transcripts,
            backend,
            threads,
            &mut |progress| {
                let _ = app_for_worker.emit("transcribe-progress", &progress);
            },
            &cancel,
        )
    })
    .await;
    if let Ok(mut jobs) = state.jobs.lock() {
        jobs.remove(&job_id);
    }
    joined.map_err(|error| AppError::new("worker_failed", error.to_string()))?
}

/// Ask a running transcription to stop between windows.
#[tauri::command]
pub fn cancel_transcribe(state: State<'_, AppState>, job_id: String) -> Result<(), AppError> {
    if let Ok(jobs) = state.jobs.lock() {
        if let Some(token) = jobs.get(&job_id) {
            token.store(true, Ordering::Relaxed);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/app/transcribe_tests.rs"]
mod tests;
