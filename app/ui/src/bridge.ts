/**
 * The one boundary between the React UI and the rest of the app.
 *
 * In the desktop shell every method calls a Tauri command. Component tests and
 * browser screenshots install a deterministic test double with `setBridge`;
 * that implementation lives in `tests/ui`, never in this shipping folder. The
 * UI never branches on which implementation it received.
 */

import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';

import captionPresets from '../../../assets/presets/captions.json';
import type {
  AppInfo,
  AudioMap,
  CaptionStyle,
  Chunk,
  ClipSpec,
  DetectedHost,
  EditorCommand,
  EditorView,
  FlowResult,
  FlowSettings,
  HostConnection,
  InstalledPack,
  JobHandle,
  MemoryCheck,
  PackManifest,
  PresetBundle,
  PresetDocuments,
  ProgressInfo,
  Range,
  RestoreOutcome,
  RunRecord,
  RunProgressInfo,
  RunReport,
  ScopeMode,
  ScopeSelection,
  SequenceInfo,
  SequenceUsage,
  Settings,
  SettingsLoad,
  SilenceResult,
  SilenceRunRequest,
  SilenceSettings,
  Transcript,
  TranscriptList,
  WaveformData,
} from './types';

export interface TranscribeRequest {
  audioPath: string;
  clips?: ClipSpec[];
  range?: Range;
  language: string;
  packId: string;
  sequenceId: string;
  sequenceName: string;
  jobId: string;
  createdAt: string;
}

export interface TranscribeHandlers {
  onProgress: (progress: ProgressInfo) => void;
}

export interface TranscribeOutcome {
  transcript: Transcript;
  backend: 'cpu' | 'gpu';
  gpuFallback?: string;
  detectedLanguage?: string;
  languageQuestion: boolean;
  uncertainWindows: number;
  windows: number;
  timings: { analyzeMs: number; decodeMs: number; flowMs: number };
}

export interface PackDownloadHandlers {
  onProgress: (progress: ProgressInfo) => void;
}

export interface SilenceRunHandlers {
  onProgress: (progress: RunProgressInfo) => void;
  onMemoryPrompt?: (prompt: import('./types').MemoryPrompt) => void;
}

export interface Bridge {
  settingsLoad(): Promise<SettingsLoad>;
  settingsSave(settings: Settings): Promise<void>;
  settingsReset(): Promise<Settings>;
  appInfo(): Promise<AppInfo>;

  detectHosts(): Promise<DetectedHost[]>;
  hostConnection(): Promise<HostConnection>;
  onHostEvent(handler: () => void): Promise<() => void>;
  hostSetupInfo(): Promise<{ premiereReady: string; resolveScripting: string }>;
  installPremiereBridge(): Promise<void>;
  checkResolveScripting(): Promise<boolean>;
  sequenceGet(): Promise<SequenceInfo>;
  scopeGet(mode: ScopeMode): Promise<ScopeSelection>;
  audioMap(trackIds: string[]): Promise<AudioMap>;
  sequenceUsage(sequenceId: string, sequenceName: string): Promise<SequenceUsage>;
  silenceMemoryCheck(cuts: number): Promise<MemoryCheck>;
  silenceRun(
    jobId: string,
    request: SilenceRunRequest,
    handlers: SilenceRunHandlers,
  ): Promise<RunReport>;
  cancelSilenceRun(jobId: string): Promise<void>;
  silenceMemoryChoice(
    jobId: string,
    choice: 'continue' | 'stopAndRestore',
  ): Promise<void>;
  pendingRestore(): Promise<RunRecord | null>;
  dismissPendingRestore(): Promise<void>;

  waveform(path: string, windowMs: number): Promise<WaveformData>;
  analyzeSilence(path: string, settings: SilenceSettings): Promise<SilenceResult>;
  waveformMap(clips: ClipSpec[], range: Range, windowMs: number): Promise<WaveformData>;
  analyzeSilenceMap(
    clips: ClipSpec[],
    range: Range,
    settings: SilenceSettings,
  ): Promise<SilenceResult>;
  playbackUrl(clips: ClipSpec[], range: Range): Promise<string | null>;

  backupCreate(): Promise<string>;
  cutApply(backupId: string, ranges: Range[]): Promise<{ applied: number; elapsedMs: number }>;
  restore(backupId: string): Promise<RestoreOutcome>;
  captionsApply(plan: {
    sequenceId: string;
    chunks: Chunk[];
    style?: CaptionStyle;
  }): Promise<{ applied: number; elapsedMs: number }>;
  runHistory(): Promise<RunRecord[]>;

  bundledPresets(): Promise<PresetDocuments>;

  presetUserLoad<T>(kind: 'silence' | 'captions'): Promise<PresetBundle<T>>;
  presetUserSave<T>(
    kind: 'silence' | 'captions',
    bundle: PresetBundle<T>,
  ): Promise<PresetBundle<T>>;
  presetImport<T>(kind: 'silence' | 'captions', text: string): Promise<PresetBundle<T>>;
  presetExport(kind: 'silence' | 'captions', bundle: PresetBundle<unknown>): Promise<string>;

  editorOpen(transcript: Transcript): Promise<EditorView>;
  editorApply(sessionId: string, command: EditorCommand): Promise<EditorView>;
  editorClose(sessionId: string): Promise<void>;

  transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<TranscribeOutcome>;
  cancelTranscribe(jobId: string): Promise<void>;
  importSrt(
    text: string,
    name: string,
    language: string,
    sequenceId: string,
  ): Promise<Transcript>;
  exportSrt(transcript: Transcript): Promise<string>;
  listTranscripts(sequenceId: string): Promise<TranscriptList>;
  openTranscript(sequenceId: string, id: string): Promise<Transcript>;
  deleteTranscript(sequenceId: string, id: string): Promise<void>;
  renameTranscript(sequenceId: string, id: string, name: string): Promise<Transcript>;
  saveTranscript(sequenceId: string, transcript: Transcript): Promise<void>;
  flowTranscript(
    transcript: Transcript,
    language: string,
    settings: FlowSettings,
  ): Promise<FlowResult>;

  listPacks(): Promise<PackManifest[]>;
  installedPacks(): Promise<InstalledPack[]>;
  downloadPack(id: string, handlers: PackDownloadHandlers): Promise<InstalledPack>;
  cancelPack(id: string): Promise<void>;
  deletePack(id: string): Promise<void>;
  verifyPack(id: string): Promise<void>;
}

/** Desktop implementation backed by Tauri commands. */
export class TauriBridge implements Bridge {
  async settingsLoad(): Promise<SettingsLoad> {
    return invoke<SettingsLoad>('settings_load');
  }

  async settingsSave(settings: Settings): Promise<void> {
    await invoke('settings_save', { settings });
  }

  async settingsReset(): Promise<Settings> {
    return invoke<Settings>('settings_reset');
  }

  async appInfo(): Promise<AppInfo> {
    return invoke<AppInfo>('app_info');
  }

  async detectHosts(): Promise<DetectedHost[]> {
    return invoke<DetectedHost[]>('detect_hosts');
  }

  async hostConnection(): Promise<HostConnection> {
    return invoke<HostConnection>('host_connection');
  }

  async onHostEvent(handler: () => void): Promise<() => void> {
    const { listen } = await import('@tauri-apps/api/event');
    return listen('bridge-event', () => handler());
  }

  async hostSetupInfo(): Promise<{ premiereReady: string; resolveScripting: string }> {
    return invoke('host_setup_info');
  }

  async installPremiereBridge(): Promise<void> {
    await invoke('install_premiere_bridge');
  }

  async checkResolveScripting(): Promise<boolean> {
    return invoke<boolean>('check_resolve_scripting');
  }

  async sequenceGet(): Promise<SequenceInfo> {
    return invoke<SequenceInfo>('sequence_get');
  }

  async scopeGet(mode: ScopeMode): Promise<ScopeSelection> {
    return invoke<ScopeSelection>('scope_get', { mode });
  }

  async audioMap(trackIds: string[]): Promise<AudioMap> {
    return invoke<AudioMap>('audio_map', { trackIds });
  }

  async sequenceUsage(
    sequenceId: string,
    sequenceName: string,
  ): Promise<SequenceUsage> {
    return invoke<SequenceUsage>('sequence_usage', { sequenceId, sequenceName });
  }

  async silenceMemoryCheck(cuts: number): Promise<MemoryCheck> {
    return invoke<MemoryCheck>('silence_memory_check', { cuts });
  }

  async silenceRun(
    jobId: string,
    request: SilenceRunRequest,
    handlers: SilenceRunHandlers,
  ): Promise<RunReport> {
    const { listen } = await import('@tauri-apps/api/event');
    let unlistenProgress: (() => void) | null = null;
    let unlistenPrompt: (() => void) | null = null;
    try {
      unlistenProgress = await listen<RunProgressInfo>('silence-progress', (event) => {
        if (event.payload.jobId !== jobId) return;
        handlers.onProgress(event.payload);
      });
      if (handlers.onMemoryPrompt) {
        unlistenPrompt = await listen<{ jobId: string; prompt: import('./types').MemoryPrompt }>(
          'silence-prompt',
          (event) => {
            if (event.payload.jobId !== jobId) return;
            handlers.onMemoryPrompt?.(event.payload.prompt);
          },
        );
      }
      return await invoke<RunReport>('silence_run', { jobId, request });
    } finally {
      unlistenProgress?.();
      unlistenPrompt?.();
    }
  }

  async cancelSilenceRun(jobId: string): Promise<void> {
    await invoke('cancel_silence_run', { jobId });
  }

  async silenceMemoryChoice(
    jobId: string,
    choice: 'continue' | 'stopAndRestore',
  ): Promise<void> {
    await invoke('silence_memory_choice', { jobId, choice });
  }

  async pendingRestore(): Promise<RunRecord | null> {
    return invoke<RunRecord | null>('pending_restore');
  }

  async dismissPendingRestore(): Promise<void> {
    await invoke('dismiss_pending_restore');
  }

  async waveform(path: string, windowMs: number): Promise<WaveformData> {
    return invoke<WaveformData>('waveform_file', { path, windowMs });
  }

  async analyzeSilence(
    path: string,
    settings: SilenceSettings,
  ): Promise<SilenceResult> {
    return invoke<SilenceResult>('analyze_silence_file', { path, settings });
  }

  async waveformMap(
    clips: ClipSpec[],
    range: Range,
    windowMs: number,
  ): Promise<WaveformData> {
    return invoke<WaveformData>('waveform_map', { clips, range, windowMs });
  }

  async analyzeSilenceMap(
    clips: ClipSpec[],
    range: Range,
    settings: SilenceSettings,
  ): Promise<SilenceResult> {
    return invoke<SilenceResult>('analyze_silence_map', { clips, range, settings });
  }

  async playbackUrl(clips: ClipSpec[], range: Range): Promise<string | null> {
    const path = await invoke<string>('render_playback', { clips, range });
    const url = convertFileSrc(path);
    const separator = url.includes('?') ? '&' : '?';
    return `${url}${separator}v=${Date.now()}`;
  }

  async backupCreate(): Promise<string> {
    const info = await invoke<{ backupId: string; sequenceName: string }>('backup_create');
    return info.backupId;
  }

  async cutApply(
    backupId: string,
    ranges: Range[],
  ): Promise<{ applied: number; elapsedMs: number }> {
    return invoke('cut_apply', { backupId, ranges });
  }

  async restore(backupId: string): Promise<RestoreOutcome> {
    return invoke<RestoreOutcome>('restore_backup', { backupId });
  }

  async captionsApply(
    plan: { sequenceId: string; chunks: Chunk[]; style?: CaptionStyle },
  ): Promise<{ applied: number; elapsedMs: number }> {
    return invoke('captions_apply', {
      plan: {
        sequenceId: plan.sequenceId,
        chunks: plan.chunks.map((chunk) => ({
          id: chunk.id,
          words: chunk.words.map((word) => ({
            text: word.text,
            startMs: word.startMs,
            endMs: word.endMs,
          })),
          lines: chunk.lines,
          startMs: chunk.displayStartMs ?? chunk.words[0]?.startMs,
          endMs:
            chunk.displayEndMs ?? chunk.words[chunk.words.length - 1]?.endMs,
          style: plan.style ?? null,
        })),
      },
    });
  }

  async runHistory(): Promise<RunRecord[]> {
    return invoke<RunRecord[]>('run_history');
  }

  async bundledPresets(): Promise<PresetDocuments> {
    return invoke<PresetDocuments>('bundled_presets');
  }

  async presetUserLoad<T>(kind: 'silence' | 'captions'): Promise<PresetBundle<T>> {
    return invoke<PresetBundle<T>>('preset_user_load', { kind });
  }

  async presetUserSave<T>(
    kind: 'silence' | 'captions',
    bundle: PresetBundle<T>,
  ): Promise<PresetBundle<T>> {
    return invoke<PresetBundle<T>>('preset_user_save', { kind, bundle });
  }

  async presetImport<T>(kind: 'silence' | 'captions', text: string): Promise<PresetBundle<T>> {
    return invoke<PresetBundle<T>>('preset_import', { kind, text });
  }

  async presetExport(
    kind: 'silence' | 'captions',
    bundle: PresetBundle<unknown>,
  ): Promise<string> {
    return invoke<string>('preset_export', { kind, bundle });
  }

  async editorOpen(transcript: Transcript): Promise<EditorView> {
    return invoke<EditorView>('editor_open', { transcript });
  }

  async editorApply(sessionId: string, command: EditorCommand): Promise<EditorView> {
    return invoke<EditorView>('editor_apply', { sessionId, command });
  }

  async editorClose(sessionId: string): Promise<void> {
    await invoke('editor_close', { sessionId });
  }

  async transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<TranscribeOutcome> {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen<ProgressInfo>('transcribe-progress', (event) => {
      if (event.payload.jobId !== request.jobId) return;
      handlers.onProgress(event.payload);
    });
    try {
      return await invoke<TranscribeOutcome>('transcribe_file', { request });
    } finally {
      unlisten();
    }
  }

  async cancelTranscribe(jobId: string): Promise<void> {
    await invoke('cancel_transcribe', { jobId });
  }

  async importSrt(
    text: string,
    name: string,
    language: string,
    sequenceId: string,
  ): Promise<Transcript> {
    return invoke<Transcript>('import_srt', {
      text,
      id: `srt-${Date.now()}`,
      name,
      language,
      createdAt: nowIso(),
      sequenceId,
    });
  }

  async exportSrt(transcript: Transcript): Promise<string> {
    return invoke<string>('export_srt', { transcript });
  }

  async listTranscripts(sequenceId: string): Promise<TranscriptList> {
    return invoke<TranscriptList>('list_transcripts', { sequenceId });
  }

  async openTranscript(sequenceId: string, id: string): Promise<Transcript> {
    return invoke<Transcript>('open_transcript', { sequenceId, transcriptId: id });
  }

  async deleteTranscript(sequenceId: string, id: string): Promise<void> {
    await invoke('delete_transcript', { sequenceId, transcriptId: id });
  }

  async renameTranscript(
    sequenceId: string,
    id: string,
    name: string,
  ): Promise<Transcript> {
    return invoke<Transcript>('rename_transcript', {
      sequenceId,
      transcriptId: id,
      name,
    });
  }

  async saveTranscript(sequenceId: string, transcript: Transcript): Promise<void> {
    await invoke('save_transcript', { sequenceId, transcript });
  }

  async flowTranscript(
    transcript: Transcript,
    language: string,
    settings: FlowSettings,
  ): Promise<FlowResult> {
    return invoke<FlowResult>('flow_transcript', {
      transcript,
      language,
      settings,
    });
  }

  async listPacks(): Promise<PackManifest[]> {
    return invoke<PackManifest[]>('list_packs');
  }

  async installedPacks(): Promise<InstalledPack[]> {
    return invoke<InstalledPack[]>('installed_packs');
  }

  async downloadPack(
    id: string,
    handlers: PackDownloadHandlers,
  ): Promise<InstalledPack> {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen<ProgressInfo>('pack-progress', (event) => {
      if (event.payload.packId !== id) return;
      handlers.onProgress(event.payload);
    });
    try {
      return await invoke<InstalledPack>('download_pack', { id });
    } finally {
      unlisten();
    }
  }

  async deletePack(id: string): Promise<void> {
    await invoke('delete_pack', { id });
  }

  async cancelPack(id: string): Promise<void> {
    await invoke('cancel_pack_download', { id });
  }

  async verifyPack(id: string): Promise<void> {
    await invoke('verify_pack', { id });
  }
}

function nowIso(): string {
  return new Date().toISOString();
}

let shared: Bridge | null = null;

/** True when the desktop shell is available. */
export function hasTauri(): boolean {
  return isTauri();
}

/** The bridge for this window. */
export function bridge(): Bridge {
  if (!shared) {
    if (hasTauri()) {
      shared = new TauriBridge();
    } else {
      // The test double lives in tests/ui and is installed with setBridge.
      // A web bundle without Tauri fails loudly instead of silently running an
      // in-memory host.
      throw new Error('The SvaraFlow desktop bridge is unavailable in this build.');
    }
  }
  return shared;
}

/** Replace the shared bridge in tests. */
export function setBridge(next: Bridge | null): void {
  shared = next;
}

/** Cancel handle for a long job. */
export function noopJob(): JobHandle {
  return { cancel: () => undefined };
}

/** The default caption style used by previews and presets. */
export function defaultStyle(): CaptionStyle {
  return structuredClone(
    (captionPresets as PresetDocuments['captions']).presets[0].value,
  );
}
