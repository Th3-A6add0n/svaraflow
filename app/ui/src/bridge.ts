/**
 * The one boundary between the React UI and the rest of the app.
 *
 * In the desktop shell every method calls a Tauri command. In a browser (Vite
 * dev server, component tests, Playwright screenshots) the same interface is
 * served by `MockBridge`, a deterministic in-memory host and audio engine. The
 * UI never branches on which implementation it received.
 */

import { invoke, isTauri } from '@tauri-apps/api/core';

import silencePresets from '../../../assets/presets/silence.json';
import captionPresets from '../../../assets/presets/captions.json';
import type {
  AppInfo,
  AudioMap,
  BreakRules,
  CaptionStyle,
  Chunk,
  DetectedHost,
  FlowResult,
  FlowSettings,
  HostConnection,
  InstalledPack,
  JobHandle,
  PackManifest,
  PresetDocuments,
  ProgressInfo,
  Range,
  RunRecord,
  ScopeMode,
  ScopeSelection,
  SequenceInfo,
  Settings,
  SettingsLoad,
  SilenceResult,
  SilenceSettings,
  Transcript,
  WaveformData,
  Word,
} from './types';

const FRAME_MS = 10;
const MOCK_DURATION_MS = 90_000;

export interface TranscribeRequest {
  audioPath: string;
  language: string;
  packId: string;
}

export interface TranscribeHandlers {
  onProgress: (progress: ProgressInfo) => void;
}

export interface PackDownloadHandlers {
  onProgress: (progress: ProgressInfo) => void;
}

export interface Bridge {
  settingsLoad(): Promise<SettingsLoad>;
  settingsSave(settings: Settings): Promise<void>;
  settingsReset(): Promise<Settings>;
  appInfo(): Promise<AppInfo>;

  detectHosts(): Promise<DetectedHost[]>;
  hostConnection(): Promise<HostConnection>;
  hostSetupInfo(): Promise<{ premiereReady: string; resolveScripting: string }>;
  installPremiereBridge(): Promise<void>;
  checkResolveScripting(): Promise<boolean>;
  sequenceGet(): Promise<SequenceInfo>;
  scopeGet(mode: ScopeMode): Promise<ScopeSelection>;
  audioMap(trackIds: string[]): Promise<AudioMap>;

  waveform(path: string, windowMs: number): Promise<WaveformData>;
  analyzeSilence(path: string, settings: SilenceSettings): Promise<SilenceResult>;

  backupCreate(): Promise<string>;
  cutApply(backupId: string, ranges: Range[]): Promise<{ applied: number; elapsedMs: number }>;
  restore(backupId: string): Promise<void>;
  captionsApply(plan: { sequenceId: string; chunks: Chunk[] }): Promise<{ applied: number; elapsedMs: number }>;
  runHistory(): Promise<RunRecord[]>;

  bundledPresets(): Promise<PresetDocuments>;

  transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<Transcript>;
  importSrt(text: string, name: string, language: string): Promise<Transcript>;
  exportSrt(transcript: Transcript): Promise<string>;
  listTranscripts(): Promise<Transcript[]>;
  deleteTranscript(id: string): Promise<void>;
  renameTranscript(id: string, name: string): Promise<Transcript>;
  flowTranscript(
    transcript: Transcript,
    language: string,
    settings: FlowSettings,
    rules: BreakRules,
  ): Promise<FlowResult>;

  listPacks(): Promise<PackManifest[]>;
  installedPacks(): Promise<InstalledPack[]>;
  downloadPack(id: string, handlers: PackDownloadHandlers): Promise<InstalledPack>;
  deletePack(id: string): Promise<void>;
  verifyPack(id: string): Promise<boolean>;
}

function nowIso(): string {
  return new Date().toISOString();
}

function readJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function writeJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // A full or disabled storage must never break a run; the in-memory
    // mutation already happened and the next session falls back to defaults.
  }
}

function defaultSettings(): Settings {
  return {
    schemaVersion: 1,
    reduceMotion: false,
    compute: { backend: 'auto' },
    models: { autoDownload: true, selectedPacks: [] },
    updateCheck: true,
    firstRunComplete: false,
    updatePromptDismissed: false,
    acknowledgedUntestedHosts: [],
  };
}

/** The mock packs shown by the wizard and the packs screen. */
export const MOCK_PACKS: PackManifest[] = [
  {
    id: 'hinglish',
    name: 'Hinglish',
    kind: 'speech',
    engine: 'whisper_cpp',
    files: [{ url: 'https://example.com/apex-q8.gguf', size: 916_455_424, sha256: '0'.repeat(64) }],
    license: { name: 'MIT', text: 'Model weights by Oriserve, converted to GGUF.' },
    attribution: 'Oriserve Whisper-Hindi2Hinglish-Apex',
    languages: ['hinglish'],
    minimumHardware: { ramMb: 4096, vramMb: 2048, diskMb: 900 },
    default: true,
  },
  {
    id: 'global',
    name: 'Global',
    kind: 'speech',
    engine: 'whisper_cpp',
    files: [{ url: 'https://example.com/turbo-q8.gguf', size: 916_455_424, sha256: '1'.repeat(64) }],
    license: { name: 'MIT', text: 'OpenAI Whisper large-v3-turbo weights.' },
    attribution: 'OpenAI Whisper large-v3-turbo',
    languages: ['en', 'es', 'fr', 'de', 'it', 'pt', 'ru', 'ar', 'vi', 'th', 'ja', 'zh', 'ko'],
    minimumHardware: { ramMb: 4096, vramMb: 2048, diskMb: 900 },
    default: true,
  },
  {
    id: 'indic',
    name: 'Indic',
    kind: 'speech',
    engine: 'onnx_runtime',
    files: [{ url: 'https://example.com/indic.onnx', size: 640_000_000, sha256: '2'.repeat(64) }],
    license: { name: 'MIT', text: 'AI4Bharat IndicConformer 600M CTC export.' },
    attribution: 'AI4Bharat IndicConformer',
    languages: ['hi', 'te', 'ta', 'ml', 'kn', 'bn', 'mr', 'ur'],
    minimumHardware: { ramMb: 8192, vramMb: 4096, diskMb: 700 },
    default: false,
  },
  {
    id: 'silero-v6',
    name: 'Speech detector',
    kind: 'vad',
    engine: 'onnx_runtime',
    files: [{ url: 'https://example.com/silero_v6.onnx', size: 2_200_000, sha256: '3'.repeat(64) }],
    license: { name: 'MIT', text: 'Silero VAD v6.' },
    attribution: 'Silero VAD',
    languages: [],
    minimumHardware: { ramMb: 1024, diskMb: 4 },
    default: true,
  },
];

function mockDbFrames(): number[] {
  const frames: number[] = [];
  const count = MOCK_DURATION_MS / FRAME_MS;
  for (let index = 0; index < count; index += 1) {
    const ms = index * FRAME_MS;
    const wave = Math.sin(ms / 700) * 2.2 + Math.sin(ms / 157) * 1.1;
    let level: number;
    if (ms < 7000 || (ms >= 10_000 && ms < 18_000)) {
      level = -23 + wave;
    } else if (ms < 10_000 || (ms >= 18_000 && ms < 20_000)) {
      level = -66 + wave * 0.2;
    } else {
      const pause = ms % 9000;
      level = pause < 1200 ? -64 + wave * 0.2 : -25 + wave;
    }
    frames.push(Math.max(-120, Math.min(-6, level)));
  }
  return frames;
}

const MOCK_DB_FRAMES = mockDbFrames();

function mockWaveform(windowMs: number): WaveformData {
  const peaks = [];
  for (let start = 0; start < MOCK_DURATION_MS; start += windowMs) {
    const index = Math.min(
      MOCK_DB_FRAMES.length - 1,
      Math.floor(start / FRAME_MS),
    );
    const amplitude = 10 ** (MOCK_DB_FRAMES[index] / 20);
    const wobble = 0.55 + 0.45 * Math.abs(Math.sin(start / 91));
    peaks.push({
      startMs: start,
      min: -amplitude * wobble,
      max: amplitude * wobble,
    });
  }
  return {
    durationMs: MOCK_DURATION_MS,
    peaks,
    dbFrames: MOCK_DB_FRAMES,
    frameMs: FRAME_MS,
  };
}

function mockAnalyze(settings: SilenceSettings): SilenceResult {
  const threshold = settings.auto ? -45 : settings.thresholdDb;
  const frameCount = MOCK_DB_FRAMES.length;
  const quiet: boolean[] = MOCK_DB_FRAMES.map((db) => db < threshold);

  // Speech shorter than keepTalksLongerThanMs becomes quiet.
  let runStart = 0;
  for (let index = 0; index <= frameCount; index += 1) {
    if (index === frameCount || !quiet[index] !== !quiet[runStart]) {
      const lengthMs = (index - runStart) * FRAME_MS;
      if (!quiet[runStart] && lengthMs < settings.keepTalksLongerThanMs) {
        for (let fill = runStart; fill < index; fill += 1) quiet[fill] = true;
      }
      runStart = index;
    }
  }

  const remove: Range[] = [];
  let index = 0;
  while (index < frameCount) {
    const isQuiet = quiet[index];
    let end = index;
    while (end < frameCount && quiet[end] === isQuiet) {
      end += 1;
    }
    if (isQuiet) {
      const startMs = index * FRAME_MS;
      const endMs = Math.min(end * FRAME_MS, MOCK_DURATION_MS);
      if (endMs - startMs >= settings.removeLongerThanMs) {
        remove.push({ startMs, endMs });
      }
    }
    index = end;
  }

  // Extend speech by the margins: shrink each removal and drop slivers.
  const keep: Range[] = [];
  let cursor = 0;
  const trimmed: Range[] = [];
  for (const range of remove) {
    const start = Math.min(
      range.endMs,
      range.startMs + settings.marginBeforeMs,
    );
    const end = Math.max(start, range.endMs - settings.marginAfterMs);
    if (end - start >= settings.removeLongerThanMs) {
      if (start > cursor) keep.push({ startMs: cursor, endMs: start });
      trimmed.push({ startMs: start, endMs: end });
      cursor = Math.max(cursor, end);
    }
  }
  if (cursor < MOCK_DURATION_MS) {
    keep.push({ startMs: cursor, endMs: MOCK_DURATION_MS });
  }
  const savedMs = trimmed.reduce(
    (total, range) => total + (range.endMs - range.startMs),
    0,
  );
  return {
    keep,
    remove: trimmed,
    savedMs,
    detectedDb: threshold,
    thresholdFallback: false,
    mode: 'remove',
  };
}

const MOCK_WORDS: Array<[string, number]> = [
  ['Aaj', 900],
  ['hum', 420],
  ['baat', 520],
  ['karenge', 700],
  ['is', 260],
  ['naye', 520],
  ['episode', 780],
  ['ke', 280],
  ['baare', 560],
  ['mein.', 620],
  ['Yeh', 380],
  ['show', 540],
  ['har', 340],
  ['hafte', 620],
  ['aata', 480],
  ['hai.', 520],
  ['Toh', 360],
  ['chaliye', 700],
  ['shuru', 560],
  ['karte', 520],
  ['hain.', 600],
];

function mockTranscript(): Transcript {
  const chunks: Chunk[] = [];
  let cursor = 1200;
  let chunkIndex = 0;
  for (let start = 0; start < MOCK_WORDS.length; start += 5) {
    const words: Word[] = [];
    for (const [text, duration] of MOCK_WORDS.slice(start, start + 5)) {
      const gap = words.length === 0 ? 0 : 90;
      const wordStart = cursor + gap;
      words.push({
        text,
        startMs: wordStart,
        endMs: wordStart + duration,
        estimated: false,
      });
      cursor = wordStart + duration;
    }
    chunks.push({
      id: `chunk-${chunkIndex + 1}`,
      words,
      hidden: false,
      locked: false,
    });
    chunkIndex += 1;
    cursor += 320;
  }
  return {
    id: `transcript-${Date.now()}`,
    name: 'Podcast episode 12',
    source: 'generated',
    language: 'hinglish',
    pack: 'hinglish',
    chunks,
    createdAt: nowIso(),
    guardEvents: [{ windowStartMs: 0, action: 're-decoded: 2 windows' }],
  };
}

function mockFlow(
  transcript: Transcript,
  settings: FlowSettings,
): FlowResult {
  const words = transcript.chunks
    .filter((chunk) => !chunk.hidden)
    .flatMap((chunk) => chunk.words);
  const chunks: Chunk[] = [];
  let current: Word[] = [];
  let currentWidth = 0;
  let index = 0;

  const flush = () => {
    if (current.length === 0) return;
    chunks.push({
      id: `flow-${chunks.length + 1}`,
      words: current,
      hidden: false,
      locked: false,
    });
    current = [];
    currentWidth = 0;
  };

  while (index < words.length) {
    const word = words[index];
    const next = words[index + 1];
    const width = [...word.text].reduce(
      (sum, character) => sum + (character.codePointAt(0)! > 0x2e80 ? 2 : 1),
      0,
    );
    const longPause =
      next !== undefined && next.startMs - word.endMs >= settings.pauseMs;
    const duration =
      current.length > 0
        ? word.endMs - current[0].startMs
        : word.endMs - word.startMs;
    if (
      current.length > 0 &&
      (current.length >= settings.maxWordsPerCaption ||
        currentWidth + width + 1 > settings.charsPerLine * settings.lines ||
        duration > settings.maxDurationMs ||
        longPause)
    ) {
      flush();
    }
    current.push(word);
    currentWidth += width + (current.length > 1 ? 1 : 0);
    index += 1;
  }
  flush();
  return {
    chunks,
    lineGapPct: settings.lineGapPct,
    minGapBetweenCaptionsMs: settings.minGapBetweenCaptionsMs,
    maxCps: settings.maxCps,
  };
}

/** Deterministic browser implementation of the bridge. */
export class MockBridge implements Bridge {
  private readonly instant: boolean;

  constructor(options: { instant?: boolean } = {}) {
    this.instant = options.instant ?? false;
  }

  async settingsLoad(): Promise<SettingsLoad> {
    const settings = readJson('svaraflow.settings', defaultSettings());
    return { settings, recovered: false, path: 'mock://settings.json' };
  }

  async settingsSave(settings: Settings): Promise<void> {
    writeJson('svaraflow.settings', settings);
  }

  async settingsReset(): Promise<Settings> {
    const settings = defaultSettings();
    writeJson('svaraflow.settings', settings);
    return settings;
  }

  async appInfo(): Promise<AppInfo> {
    return {
      version: '0.1.0-mock',
      settingsPath: 'mock://settings.json',
      platform: 'browser',
    };
  }

  async detectHosts(): Promise<DetectedHost[]> {
    const premiereInstalled = localStorage.getItem('svaraflow.premiere-installed') === '1';
    const resolveChecked = localStorage.getItem('svaraflow.resolve-checked') === '1';
    return [
      {
        id: 'premiere',
        name: 'Adobe Premiere Pro',
        version: '26.5.2',
        status: premiereInstalled ? 'ready' : 'needsSetup',
        note: 'Tested version.',
      },
      {
        id: 'resolve',
        name: 'DaVinci Resolve Studio',
        version: '21.2.1',
        status: resolveChecked ? 'ready' : 'needsSetup',
        note: 'Tested version.',
      },
    ];
  }

  async hostConnection(): Promise<HostConnection> {
    const hosts = await this.detectHosts();
    return { connected: true, host: hosts[0] };
  }

  async hostSetupInfo(): Promise<{ premiereReady: string; resolveScripting: string }> {
    return {
      premiereReady: 'Restart Premiere Pro after the bridge is installed.',
      resolveScripting:
        'Resolve > Preferences > System > General > External scripting using > Local',
    };
  }

  async installPremiereBridge(): Promise<void> {
    localStorage.setItem('svaraflow.premiere-installed', '1');
  }

  async checkResolveScripting(): Promise<boolean> {
    localStorage.setItem('svaraflow.resolve-checked', '1');
    return true;
  }

  async sequenceGet(): Promise<SequenceInfo> {
    return {
      id: 'mock-sequence',
      name: 'Podcast episode 12',
      fps: 25,
      width: 1920,
      height: 1080,
      tracks: [
        { id: 'A1', name: 'A1 · Dialogue', locked: false },
        { id: 'A2', name: 'A2 · Music', locked: true },
      ],
      hasSequence: true,
    };
  }

  async scopeGet(mode: ScopeMode): Promise<ScopeSelection> {
    const ranges =
      mode === 'inout'
        ? [{ startMs: 5_000, endMs: 42_000 }]
        : [{ startMs: 0, endMs: MOCK_DURATION_MS }];
    return {
      mode,
      ranges,
      trackIds: mode === 'selected' ? ['A1'] : ['A1', 'A2'],
      selectedClipIds: mode === 'selected' ? ['clip-1'] : [],
    };
  }

  async audioMap(trackIds: string[]): Promise<AudioMap> {
    return {
      durationMs: MOCK_DURATION_MS,
      clips: trackIds.map((_trackId, index) => ({
        id: `clip-${index + 1}`,
        path: 'mock://audio.wav',
        srcInMs: 0,
        srcOutMs: MOCK_DURATION_MS,
        timelineStartMs: 0,
        speed: 1,
        enabled: true,
        gainDb: 0,
      })),
    };
  }

  async waveform(_path: string, windowMs: number): Promise<WaveformData> {
    return mockWaveform(Math.max(5, windowMs));
  }

  async analyzeSilence(
    _path: string,
    settings: SilenceSettings,
  ): Promise<SilenceResult> {
    return mockAnalyze(settings);
  }

  async backupCreate(): Promise<string> {
    return `backup-${Date.now()}`;
  }

  async cutApply(
    backupId: string,
    ranges: Range[],
  ): Promise<{ applied: number; elapsedMs: number }> {
    const runs = readJson<RunRecord[]>('svaraflow.runs', []);
    runs.unshift({
      id: `run-${Date.now()}`,
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId,
      at: nowIso(),
      savedMs: ranges.reduce((total, range) => total + range.endMs - range.startMs, 0),
      restoreAvailable: true,
    });
    writeJson('svaraflow.runs', runs.slice(0, 20));
    return { applied: ranges.length, elapsedMs: 900 };
  }

  async restore(backupId: string): Promise<void> {
    const runs = readJson<RunRecord[]>('svaraflow.runs', []);
    writeJson(
      'svaraflow.runs',
      runs.map((run) =>
        run.backupId === backupId ? { ...run, restoreAvailable: false } : run,
      ),
    );
  }

  async captionsApply(
    plan: { sequenceId: string; chunks: Chunk[] },
  ): Promise<{ applied: number; elapsedMs: number }> {
    const runs = readJson<RunRecord[]>('svaraflow.runs', []);
    runs.unshift({
      id: `run-${Date.now()}`,
      kind: 'captions',
      sequenceName: 'Podcast episode 12',
      backupId: `backup-${Date.now()}`,
      at: nowIso(),
      restoreAvailable: true,
    });
    writeJson('svaraflow.runs', runs.slice(0, 20));
    return { applied: plan.chunks.length, elapsedMs: 1200 };
  }

  async runHistory(): Promise<RunRecord[]> {
    return readJson<RunRecord[]>('svaraflow.runs', []);
  }

  async bundledPresets(): Promise<PresetDocuments> {
    return {
      silence: silencePresets as PresetDocuments['silence'],
      captions: captionPresets as PresetDocuments['captions'],
    };
  }

  async transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<Transcript> {
    const stages: ProgressInfo[] = [
      { stage: 'analysing', percent: 8, message: 'Finding speech' },
      { stage: 'decoding', percent: 35, message: 'Decoding windows', etaMs: 8000 },
      { stage: 'decoding', percent: 70, message: 'Decoding windows', etaMs: 3000 },
      { stage: 'chunking', percent: 92, message: 'Breaking lines' },
    ];
    for (const stage of stages) {
      handlers.onProgress(stage);
      if (!this.instant) {
        await new Promise((resolve) => setTimeout(resolve, 30));
      }
    }
    handlers.onProgress({ stage: 'done', percent: 100 });
    const transcript = mockTranscript();
    transcript.language = request.language;
    transcript.pack = request.packId;
    const history = readJson<Transcript[]>('svaraflow.transcripts', []);
    writeJson('svaraflow.transcripts', [transcript, ...history].slice(0, 20));
    return transcript;
  }

  async importSrt(
    text: string,
    name: string,
    language: string,
  ): Promise<Transcript> {
    if (!text.includes('-->')) {
      throw new Error('SRT has no timestamp lines');
    }
    const transcript = mockTranscript();
    transcript.source = 'srt';
    transcript.name = name;
    transcript.language = language;
    transcript.pack = '';
    const history = readJson<Transcript[]>('svaraflow.transcripts', []);
    writeJson('svaraflow.transcripts', [transcript, ...history].slice(0, 20));
    return transcript;
  }

  async listTranscripts(): Promise<Transcript[]> {
    return readJson<Transcript[]>('svaraflow.transcripts', []);
  }

  async deleteTranscript(id: string): Promise<void> {
    const history = readJson<Transcript[]>('svaraflow.transcripts', []);
    writeJson(
      'svaraflow.transcripts',
      history.filter((transcript) => transcript.id !== id),
    );
  }

  async renameTranscript(id: string, name: string): Promise<Transcript> {
    const history = readJson<Transcript[]>('svaraflow.transcripts', []);
    const next = history.map((transcript) =>
      transcript.id === id ? { ...transcript, name } : transcript,
    );
    writeJson('svaraflow.transcripts', next);
    return next.find((transcript) => transcript.id === id) ?? mockTranscript();
  }

  async exportSrt(transcript: Transcript): Promise<string> {
    let cue = 1;
    const pad = (value: number, size = 2) => String(value).padStart(size, '0');
    const stamp = (ms: number) => {
      const hours = Math.floor(ms / 3_600_000);
      const minutes = Math.floor((ms % 3_600_000) / 60_000);
      const seconds = Math.floor((ms % 60_000) / 1000);
      return `${pad(hours)}:${pad(minutes)}:${pad(seconds)},${pad(ms % 1000, 3)}`;
    };
    return transcript.chunks
      .filter((chunk) => !chunk.hidden && chunk.words.length > 0)
      .map((chunk) => {
        const start = chunk.displayStartMs ?? chunk.words[0].startMs;
        const end =
          chunk.displayEndMs ?? chunk.words[chunk.words.length - 1].endMs;
        const line = `${cue++}\n${stamp(start)} --> ${stamp(end)}\n${chunk.words
          .map((word) => word.text)
          .join(' ')}\n`;
        return line;
      })
      .join('\n');
  }

  async flowTranscript(
    transcript: Transcript,
    _language: string,
    settings: FlowSettings,
  ): Promise<FlowResult> {
    return mockFlow(transcript, settings);
  }

  async listPacks(): Promise<PackManifest[]> {
    return MOCK_PACKS;
  }

  async installedPacks(): Promise<InstalledPack[]> {
    const installed = readJson<string[]>('svaraflow.packs', []);
    return MOCK_PACKS.map((pack) => {
      const total = pack.files.reduce((sum, file) => sum + file.size, 0);
      return {
        id: pack.id,
        state: installed.includes(pack.id) ? 'installed' : 'missing',
        bytes: installed.includes(pack.id) ? total : 0,
        totalBytes: total,
      };
    });
  }

  async downloadPack(
    id: string,
    handlers: PackDownloadHandlers,
  ): Promise<InstalledPack> {
    const pack = MOCK_PACKS.find((entry) => entry.id === id);
    if (!pack) throw new Error(`unknown pack ${id}`);
    const total = pack.files.reduce((sum, file) => sum + file.size, 0);
    for (const percent of [5, 24, 51, 78, 96, 100]) {
      handlers.onProgress({
        stage: percent === 100 ? 'verifying' : 'downloading',
        percent,
        message:
          percent === 100
            ? `Checking SHA-256 · file 1 of ${pack.files.length}`
            : `Downloading file 1 of ${pack.files.length}`,
      });
      if (!this.instant) {
        await new Promise((resolve) => setTimeout(resolve, 25));
      }
    }
    const installed = readJson<string[]>('svaraflow.packs', []);
    if (!installed.includes(id)) installed.push(id);
    writeJson('svaraflow.packs', installed);
    return { id, state: 'installed', bytes: total, totalBytes: total };
  }

  async deletePack(id: string): Promise<void> {
    const installed = readJson<string[]>('svaraflow.packs', []);
    writeJson(
      'svaraflow.packs',
      installed.filter((entry) => entry !== id),
    );
  }

  async verifyPack(id: string): Promise<boolean> {
    const installed = readJson<string[]>('svaraflow.packs', []);
    return installed.includes(id);
  }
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

  async waveform(path: string, windowMs: number): Promise<WaveformData> {
    return invoke<WaveformData>('waveform_file', { path, windowMs });
  }

  async analyzeSilence(
    path: string,
    settings: SilenceSettings,
  ): Promise<SilenceResult> {
    return invoke<SilenceResult>('analyze_silence_file', { path, settings });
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

  async restore(backupId: string): Promise<void> {
    await invoke('restore_backup', { backupId });
  }

  async captionsApply(
    plan: { sequenceId: string; chunks: Chunk[] },
  ): Promise<{ applied: number; elapsedMs: number }> {
    return invoke('captions_apply', {
      plan: {
        sequenceId: plan.sequenceId,
        chunks: plan.chunks,
      },
    });
  }

  async runHistory(): Promise<RunRecord[]> {
    return invoke<RunRecord[]>('run_history');
  }

  async bundledPresets(): Promise<PresetDocuments> {
    return invoke<PresetDocuments>('bundled_presets');
  }

  async transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<Transcript> {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen<ProgressInfo>('transcribe-progress', (event) => {
      handlers.onProgress(event.payload);
    });
    try {
      return await invoke<Transcript>('transcribe_file', { request });
    } finally {
      unlisten();
    }
  }

  async importSrt(
    text: string,
    name: string,
    language: string,
  ): Promise<Transcript> {
    return invoke<Transcript>('import_srt', {
      text,
      id: `srt-${Date.now()}`,
      name,
      language,
      createdAt: nowIso(),
    });
  }

  async exportSrt(transcript: Transcript): Promise<string> {
    return invoke<string>('export_srt', { transcript });
  }

  async listTranscripts(): Promise<Transcript[]> {
    return [];
  }

  async deleteTranscript(): Promise<void> {
    throw new Error('Transcript history arrives with T7 storage');
  }

  async renameTranscript(): Promise<Transcript> {
    throw new Error('Transcript history arrives with T7 storage');
  }

  async flowTranscript(
    transcript: Transcript,
    language: string,
    settings: FlowSettings,
    rules: BreakRules,
  ): Promise<FlowResult> {
    return invoke<FlowResult>('flow_transcript', {
      transcript,
      language,
      settings,
      rules,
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

  async verifyPack(id: string): Promise<boolean> {
    return invoke<boolean>('verify_pack', { id });
  }
}

/** True when the desktop shell is available. */
export function hasTauri(): boolean {
  return isTauri();
}

let shared: Bridge | null = null;

/** The bridge for this window; the mock is used in a plain browser. */
export function bridge(): Bridge {
  if (!shared) {
    shared = hasTauri() ? new TauriBridge() : new MockBridge();
  }
  return shared;
}

/** Replace the shared bridge in tests. */
export function setBridge(next: Bridge | null): void {
  shared = next;
}

/** Cancel handle for a mock long job. */
export function noopJob(): JobHandle {
  return { cancel: () => undefined };
}

export const MOCK_DURATION = MOCK_DURATION_MS;

/** The default caption style used by the mock and by previews. */
export function defaultStyle(): CaptionStyle {
  return structuredClone(
    (captionPresets as PresetDocuments['captions']).presets[0].value,
  );
}
