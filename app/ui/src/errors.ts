/**
 * Bridge and Tauri error codes mapped to one user-facing sentence each.
 *
 * The mapping is data: a new code without an entry falls back to the message
 * the layer sent, so a host never blocks silently.
 */

export const ERROR_MESSAGES: Record<string, string> = {
  host_disconnected: 'The host bridge disconnected. Reopen the host panel or restart the app.',
  host_timeout: 'The host did not answer in time. Check that the sequence is open and try again.',
  host_unauthorized: 'The bridge token did not match. Restart the app so a fresh token is written.',
  host_busy: 'Another bridge client is already connected. Close the other panel and try again.',
  unauthorized: 'The bridge token is missing or wrong. Restart the app so a fresh token is written.',
  busy: 'Another bridge client is already connected. Close the other panel and try again.',
  malformed_version: 'The bridge sent a version string the app cannot read. Restart both sides.',
  invalid_payload: 'The bridge sent a message with the wrong fields. Restart the host panel.',
  bridge_unavailable: 'The local bridge server did not start. Restart the app.',
  bridge_failed: 'The bridge could not complete the request. Try again.',
  media_missing: 'The audio file is missing. Relink the media in the host and try again.',
  media_unsupported: 'The audio codec is not supported. Convert the file to WAV, FLAC, MP3 or AAC.',
  audio_decode: 'The audio could not be decoded. Check the file and try again.',
  transcript_invalid: 'The transcript is not valid. Fix the highlighted word or chunk and try again.',
  preset_invalid: 'The preset file is not valid. Import a preset exported by SvaraFlow.',
  preset_kind: 'That preset file belongs to the other tool. Import a matching preset.',
  preset_read: 'The preset file could not be read. Check the folder permissions.',
  preset_version: 'The preset comes from a newer build. Update SvaraFlow.',
  preset_write: 'The preset could not be saved. Check the folder permissions.',
  worker_failed: 'The background worker stopped. Try again.',
  settings_read: 'The settings file could not be read. Defaults are in use.',
  settings_write: 'The settings file could not be saved. Check the folder permissions.',
  settings_invalid: 'The settings file is not valid. Defaults are in use.',
  settings_newer: 'The settings file comes from a newer build. Defaults are in use.',
  settings_version: 'The settings version is not supported by this build.',
  settings_threads: 'Threads must be between 1 and 64.',
  settings_pack: 'The selected pack list is invalid.',
  pack_missing: 'That language pack is not installed. Download it from the packs screen.',
  pack_checksum: 'The download failed its SHA-256 check. Download it again.',
  pack_size: 'The model file has the wrong size. Download the pack again.',
  pack_delete: 'The model file could not be deleted. Close any program using it and try again.',
  pack_verify: 'The model file could not be read for verification. Download the pack again.',
  pack_license: 'The model licence notice could not be written. Check the data folder permissions.',
  pack_catalog: 'The language pack catalog is not valid. Reinstall the app.',
  pack_unknown: 'That language pack is not in this build.',
  pack_unsupported: 'That language pack is not available in this build yet.',
  pack_invalid: 'The model file is damaged or not supported. Download the pack again.',
  language_pack_mismatch: 'That language does not match the selected pack. Choose the other pack.',
  break_rules: 'The line-break rules for this language are missing or invalid.',
  vad_failed: 'The speech detector could not start. Check that the Silero pack is installed.',
  download_failed: 'The download did not finish. Check the connection and try again.',
  download_cancelled: 'The download was cancelled.',
  download_busy: 'That pack is already downloading.',
  disk_full: 'There is not enough disk space for this download.',
  transcribe_cancelled: 'The transcription was cancelled.',
  srt_invalid: 'The SRT file is not valid. Check its cue numbers and timecodes.',
  editor_missing: 'The editor session expired. Reopen the transcript and try again.',
  host_setup_unavailable: 'Host setup is not available in this build.',
  playback_write: 'The preview audio could not be written. Check the data folder permissions.',
  job_busy: 'That job is already running.',
  transcript_missing: 'That transcript is no longer on disk. Choose another one.',
  transcript_write: 'The transcript could not be saved. Check the data folder permissions.',
  transcript_migrate_failed: 'The transcripts could not be moved to the restored sequence. Restore again from the journal.',
  transcript_migrate_conflict: 'A transcript file already exists for the restored sequence. Remove the duplicate and restore again.',
  host_locked: 'The host reports a locked track. The run is still allowed.',
  sequence_missing: 'Open a sequence in the host first.',
  unsupported_protocol_version: 'The host bridge speaks a newer protocol. Update both sides.',
  malformed_json: 'The host bridge sent a malformed message. Restart the host panel.',
  authentication_required: 'The host bridge did not authenticate. Restart the app.',
  unsupported_request: 'The host sent a request the app does not accept.',
  transcribe_failed: 'Transcription failed. Check the model pack and try again.',
  flow_failed: 'The caption line breaks could not be computed. Change the language or settings and try again.',
  captions_failed: 'The caption sequence could not be created. The backup is untouched.',
  silence_failed: 'The silence analysis failed. Check the audio and try again.',
  silence_analysis: 'Silence analysis failed. Check the audio and try again.',
  empty_scope: 'The selected scope has no time range. Choose another scope and try again.',
  no_audio_scope: 'The selected analyse tracks have no audio clips in scope. Choose another audio track.',
  sequence_timebase_missing: 'The host did not report the sequence frame rate. Reopen the sequence and try again.',
  audio_render_missing: 'The host render fallback did not produce an audio file. Try again.',
  audio_render_decode: 'The host-rendered audio could not be decoded. Check the media and try again.',
  backup_failed: 'The backup could not be created, so the run was blocked.',
  host_batch_failed: 'The host could not apply a cut batch. Restore the backup and try again.',
  state_mismatch: 'The timeline changed during the run. The run stopped at a batch boundary; restore the backup.',
  transitions_failed: 'The transitions could not be restored. Restore the backup or adjust them in Premiere.',
  markers_failed: 'The sequence markers could not be moved. Restore the backup and try again.',
  readback_failed: 'The edited sequence could not be read back for verification. Restore the backup and try again.',
  verification_failed: 'The cut did not match the expected clips. Restore the backup and try again.',
  uxp_retry_exhausted: 'Premiere did not complete the cut after several retries. Restore the backup and try again.',
  batch_action_mismatch: 'The host reported a different number of cut actions than planned. Restore the backup and try again.',
  restore_failed: 'The backup could not be restored. Open the host bin and restore it by hand.',
  restore_required: 'An unfinished cut was recorded for this sequence. Restore its backup before starting another run.',
  lock_restore_failed: 'The original track lock state could not be restored. Restore the backup or restart the app.',
  output_restore_failed: 'The original track output state could not be restored. Restore the backup or restart the app.',
  plan_implausible: 'The cut plan looked implausible for this audio, so nothing was changed.',
  run_state: 'The run state is unavailable. Restart the app and try again.',
};

export function errorMessage(code: string, fallback?: string): string {
  return ERROR_MESSAGES[code] ?? fallback ?? `Something went wrong (${code}).`;
}

/** True when a run stopped because a model pack is missing or damaged. */
export function isPackError(code?: string): boolean {
  return (
    code === 'pack_missing' ||
    code === 'pack_checksum' ||
    code === 'pack_size' ||
    code === 'pack_verify' ||
    code === 'pack_invalid' ||
    code === 'vad_failed'
  );
}

export function describeError(error: unknown): string {
  if (typeof error === 'string') {
    return errorMessage(error, error);
  }
  if (error && typeof error === 'object') {
    const record = error as { code?: unknown; message?: unknown };
    if (typeof record.code === 'string') {
      const fallback = typeof record.message === 'string' ? record.message : undefined;
      // The SRT parser line is part of the user-facing remedy, so keep it even
      // though the code has a generic sentence.
      if (record.code === 'srt_invalid' && fallback) {
        return `${errorMessage(record.code, fallback)} ${fallback}`;
      }
      return errorMessage(record.code, fallback);
    }
    if (typeof record.message === 'string') {
      return record.message;
    }
  }
  if (error instanceof Error) return error.message;
  return 'Something went wrong.';
}
