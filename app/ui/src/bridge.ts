/**
 * The one boundary between the React UI and the rest of the app.
 *
 * In the desktop shell every method calls a Tauri command. In a browser (Vite
 * dev server, component tests, Playwright screenshots) the same interface is
 * served by `MockBridge`, a deterministic in-memory host and audio engine. The
 * UI never branches on which implementation it received.
 */

import { convertFileSrc, invoke, isTauri } from '@tauri-apps/api/core';

import silencePresets from '../../../assets/presets/silence.json';
import captionPresets from '../../../assets/presets/captions.json';
import packCatalog from '../../../assets/packs.json';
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
  PackManifest,
  PresetBundle,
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
  TranscriptList,
  WaveformData,
  Word,
} from './types';

const FRAME_MS = 10;
const MOCK_DURATION_MS = 90_000;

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
  waveformMap(clips: ClipSpec[], range: Range, windowMs: number): Promise<WaveformData>;
  analyzeSilenceMap(
    clips: ClipSpec[],
    range: Range,
    settings: SilenceSettings,
  ): Promise<SilenceResult>;
  playbackUrl(clips: ClipSpec[], range: Range): Promise<string | null>;

  backupCreate(): Promise<string>;
  cutApply(backupId: string, ranges: Range[]): Promise<{ applied: number; elapsedMs: number }>;
  restore(backupId: string): Promise<void>;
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

const MOCK_TRANSCRIPT_PREFIX = 'svaraflow.transcripts.';

function transcriptKey(sequenceId: string): string {
  return `${MOCK_TRANSCRIPT_PREFIX}${sequenceId || 'default'}`;
}

interface MockEditorSession {
  transcript: Transcript;
  undo: Transcript[];
  redo: Transcript[];
}

function cloneTranscript(transcript: Transcript): Transcript {
  return structuredClone(transcript);
}

function mockView(sessionId: string, session: MockEditorSession, changed: number): EditorView {
  return {
    sessionId,
    transcript: cloneTranscript(session.transcript),
    canUndo: session.undo.length > 0,
    canRedo: session.redo.length > 0,
    undoLen: session.undo.length,
    changed,
  };
}

function mockEditorCommand(session: MockEditorSession, command: EditorCommand): number {
  const snapshot = cloneTranscript(session.transcript);
  const record = () => {
    session.undo.push(snapshot);
    if (session.undo.length > 256) session.undo.shift();
    session.redo = [];
  };
  const chunkIndex = (id: string) =>
    session.transcript.chunks.findIndex((chunk) => chunk.id === id);

  if (command.kind === 'undo') {
    const previous = session.undo.pop();
    if (!previous) return 0;
    session.redo.push(cloneTranscript(session.transcript));
    session.transcript = previous;
    return 1;
  }
  if (command.kind === 'redo') {
    const next = session.redo.pop();
    if (!next) return 0;
    session.undo.push(cloneTranscript(session.transcript));
    session.transcript = next;
    return 1;
  }
  if (command.kind === 'rename') {
    if (!command.name.trim()) throw new Error('transcript_invalid');
    session.transcript.name = command.name.trim();
    return 1;
  }

  const index = 'chunkId' in command ? chunkIndex(command.chunkId) : -1;
  if ('chunkId' in command && index < 0) throw new Error('transcript_invalid');
  record();
  switch (command.kind) {
    case 'split': {
      const chunk = session.transcript.chunks[index];
      if (command.wordIndex <= 0 || command.wordIndex >= chunk.words.length) {
        throw new Error('transcript_invalid');
      }
      const left: Chunk = {
        ...chunk,
        id: `${chunk.id}-a`,
        words: chunk.words.slice(0, command.wordIndex),
        locked: true,
      };
      const right: Chunk = {
        ...chunk,
        id: `${chunk.id}-b`,
        words: chunk.words.slice(command.wordIndex),
        locked: true,
      };
      session.transcript.chunks.splice(index, 1, left, right);
      return 1;
    }
    case 'join': {
      const leftIndex = chunkIndex(command.leftId);
      const left = session.transcript.chunks[leftIndex];
      const right = session.transcript.chunks.find((chunk) => chunk.id === command.rightId);
      if (!left || !right) throw new Error('transcript_invalid');
      session.transcript.chunks = session.transcript.chunks
        .filter((chunk) => chunk.id !== command.rightId)
        .map((chunk) =>
          chunk.id === command.leftId
            ? { ...chunk, words: [...chunk.words, ...right.words], locked: true }
            : chunk,
        );
      return 1;
    }
    case 'addWord': {
      const chunk = session.transcript.chunks[index];
      const previousEnd = command.index > 0 ? chunk.words[command.index - 1].endMs : 0;
      const nextStart =
        command.index < chunk.words.length ? chunk.words[command.index].startMs : previousEnd + 200;
      if (nextStart <= previousEnd) throw new Error('transcript_invalid');
      const end = Math.min(nextStart, previousEnd + 200);
      const word = {
        text: command.text || 'new',
        startMs: previousEnd,
        endMs: end,
        estimated: true,
      };
      chunk.words.splice(command.index, 0, word);
      chunk.locked = true;
      return 1;
    }
    case 'removeWord': {
      const chunk = session.transcript.chunks[index];
      if (command.index >= chunk.words.length) throw new Error('transcript_invalid');
      chunk.words.splice(command.index, 1);
      chunk.locked = true;
      return 1;
    }
    case 'editWord': {
      const chunk = session.transcript.chunks[index];
      if (command.index >= chunk.words.length) throw new Error('transcript_invalid');
      chunk.words[command.index].text = command.text;
      chunk.locked = true;
      return 1;
    }
    case 'findReplace': {
      if (!command.query) return 0;
      const escaped = command.query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const expression = new RegExp(escaped, command.matchCase ? 'g' : 'gi');
      let changed = 0;
      for (const chunk of session.transcript.chunks) {
        let touched = false;
        for (const word of chunk.words) {
          const matches = word.text.match(expression);
          if (matches) {
            changed += matches.length;
            word.text = word.text.replace(expression, command.replacement);
            touched = true;
          }
        }
        if (touched) chunk.locked = true;
      }
      return changed;
    }
    case 'removePunctuation': {
      const punctuation = /[.,!?;:'"()[\]{}<>…—–\-।॥“”‘’]/g;
      let changed = 0;
      for (const chunk of session.transcript.chunks) {
        let touched = false;
        for (const word of chunk.words) {
          const next = word.text.replace(punctuation, '').trim();
          if (next !== word.text) {
            word.text = next;
            touched = true;
            changed += 1;
          }
        }
        if (touched) chunk.locked = true;
      }
      return changed;
    }
    case 'splitByCharacters': {
      const delimiters = new Set(command.characters.replace(/\s/g, '').split(''));
      const split: Chunk[] = [];
      for (const chunk of session.transcript.chunks) {
        let current: Word[] = [];
        for (const word of chunk.words) {
          current.push(word);
          if ([...word.text].some((character) => delimiters.has(character))) {
            split.push({ ...chunk, id: `${chunk.id}-${split.length}`, words: current, locked: true });
            current = [];
          }
        }
        if (current.length > 0) {
          split.push({ ...chunk, id: `${chunk.id}-${split.length}`, words: current, locked: true });
        }
      }
      session.transcript.chunks = split;
      return split.length;
    }
    case 'mergeNearby': {
      const gap = command.gapMs ?? 400;
      const merged: Chunk[] = [];
      for (const chunk of session.transcript.chunks) {
        const previous = merged[merged.length - 1];
        const distance =
          previous && previous.words.length > 0 && chunk.words.length > 0
            ? chunk.words[0].startMs - previous.words[previous.words.length - 1].endMs
            : Number.POSITIVE_INFINITY;
        if (previous && !previous.locked && !chunk.locked && distance <= gap) {
          previous.words = [...previous.words, ...chunk.words];
        } else {
          merged.push(chunk);
        }
      }
      session.transcript.chunks = merged;
      return merged.length;
    }
    case 'setHidden': {
      session.transcript.chunks[index].hidden = command.hidden;
      return 1;
    }
    case 'setLocked': {
      session.transcript.chunks[index].locked = command.locked;
      return 1;
    }
    case 'deleteChunk': {
      session.transcript.chunks.splice(index, 1);
      return 1;
    }
    default:
      return 0;
  }
}
export const MOCK_PACKS: PackManifest[] = (packCatalog as { packs: PackManifest[] }).packs;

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
function mockFlag(name: string): boolean {
  try {
    return localStorage.getItem(`svaraflow.mock-${name}`) === '1';
  } catch {
    return false;
  }
}

export class MockBridge implements Bridge {
  private readonly instant: boolean;
  private readonly cancelled = new Set<string>();
  private readonly cancelledJobs = new Set<string>();
  private readonly editors = new Map<string, MockEditorSession>();
  private editorSeq = 0;
  private questionAsked = false;

  constructor(options: { instant?: boolean } = {}) {
    this.instant = options.instant ?? false;
  }

  private pause(ms = 30): Promise<void> {
    if (this.instant) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, mockFlag('slow') ? 600 : ms));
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
      gpuBuilt: false,
      presetsFolder: 'mock://presets',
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
    if (mockFlag('disconnected')) return { connected: false, host: null };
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
    if (mockFlag('no-sequence')) {
      throw Object.assign(new Error('no sequence'), { code: 'sequence_missing' });
    }
    const tracks = mockFlag('no-tracks')
      ? []
      : [
          { id: 'A1', name: 'A1 · Dialogue', locked: false },
          { id: 'A2', name: 'A2 · Music', locked: true },
        ];
    return {
      id: 'mock-sequence',
      name: 'Podcast episode 12',
      fps: 25,
      width: 1920,
      height: 1080,
      tracks,
      hasSequence: true,
    };
  }

  async scopeGet(mode: ScopeMode): Promise<ScopeSelection> {
    if (mockFlag('empty-scope')) {
      return { mode, ranges: [], trackIds: [], selectedClipIds: [] };
    }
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

  async waveformMap(
    _clips: ClipSpec[],
    _range: Range,
    windowMs: number,
  ): Promise<WaveformData> {
    return mockWaveform(Math.max(5, windowMs));
  }

  async analyzeSilenceMap(
    _clips: ClipSpec[],
    _range: Range,
    settings: SilenceSettings,
  ): Promise<SilenceResult> {
    return mockAnalyze(settings);
  }

  async playbackUrl(): Promise<string | null> {
    return null;
  }

  async backupCreate(): Promise<string> {
    if (mockFlag('backup-failed')) {
      throw Object.assign(new Error('backup failed'), { code: 'backup_failed' });
    }
    return `backup-${Date.now()}`;
  }

  async cutApply(
    backupId: string,
    ranges: Range[],
  ): Promise<{ applied: number; elapsedMs: number }> {
    if (mockFlag('bridge-lost')) {
      throw Object.assign(new Error('bridge lost'), { code: 'host_disconnected' });
    }
    if (mockFlag('disk-low')) {
      throw Object.assign(new Error('disk full'), { code: 'disk_full' });
    }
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

  async presetUserLoad<T>(kind: 'silence' | 'captions'): Promise<PresetBundle<T>> {
    return readJson<PresetBundle<T>>(`svaraflow.presets.${kind}`, {
      kind,
      schemaVersion: 1,
      presets: [],
    } as PresetBundle<T>);
  }

  async presetUserSave<T>(
    kind: 'silence' | 'captions',
    bundle: PresetBundle<T>,
  ): Promise<PresetBundle<T>> {
    writeJson(`svaraflow.presets.${kind}`, bundle);
    return bundle;
  }

  async presetImport<T>(kind: 'silence' | 'captions', text: string): Promise<PresetBundle<T>> {
    const bundle = JSON.parse(text) as PresetBundle<T>;
    if (!Array.isArray(bundle.presets) || bundle.kind !== kind) {
      throw new Error('preset_invalid');
    }
    return bundle;
  }

  async presetExport(
    kind: 'silence' | 'captions',
    bundle: PresetBundle<unknown>,
  ): Promise<string> {
    if (bundle.kind !== kind) throw new Error('preset_invalid');
    return JSON.stringify(bundle, null, 2);
  }

  async editorOpen(transcript: Transcript): Promise<EditorView> {
    this.editorSeq += 1;
    const sessionId = `mock-editor-${this.editorSeq}`;
    const session: MockEditorSession = {
      transcript: cloneTranscript(transcript),
      undo: [],
      redo: [],
    };
    this.editors.set(sessionId, session);
    return mockView(sessionId, session, 0);
  }

  async editorApply(sessionId: string, command: EditorCommand): Promise<EditorView> {
    const session = this.editors.get(sessionId);
    if (!session) throw new Error('editor_missing');
    const changed = mockEditorCommand(session, command);
    return mockView(sessionId, session, changed);
  }

  async editorClose(sessionId: string): Promise<void> {
    this.editors.delete(sessionId);
  }

  async transcribe(
    request: TranscribeRequest,
    handlers: TranscribeHandlers,
  ): Promise<TranscribeOutcome> {
    if (mockFlag('damaged-pack')) {
      throw Object.assign(new Error('checksum mismatch'), { code: 'pack_checksum' });
    }
    const stages: ProgressInfo[] = [
      { stage: 'analysing', percent: 8, message: 'Finding speech' },
      { stage: 'decoding', percent: 35, message: 'Decoding windows', etaMs: 8000 },
      { stage: 'decoding', percent: 70, message: 'Decoding windows', etaMs: 3000 },
      { stage: 'chunking', percent: 92, message: 'Breaking lines' },
    ];
    for (const stage of stages) {
      if (this.cancelledJobs.has(request.jobId)) {
        this.cancelledJobs.delete(request.jobId);
        throw new Error('transcribe_cancelled');
      }
      handlers.onProgress(stage);
      await this.pause();
    }
    this.cancelledJobs.delete(request.jobId);
    handlers.onProgress({ stage: 'done', percent: 100 });
    const transcript = mockTranscript();
    transcript.language = request.language;
    transcript.pack = request.packId;
    transcript.name = `${request.sequenceName || 'Sequence'} captions`;
    transcript.createdAt = request.createdAt;
    if (mockFlag('guard-fired')) {
      transcript.guardEvents = [
        { windowStartMs: 0, action: 'initial' },
        { windowStartMs: 0, action: 'retry_no_context' },
      ];
    }
    const history = readJson<Transcript[]>(transcriptKey(request.sequenceId), []);
    writeJson(transcriptKey(request.sequenceId), [transcript, ...history].slice(0, 20));
    const question =
      mockFlag('language-question') && !this.questionAsked;
    if (question) this.questionAsked = true;
    return {
      transcript,
      backend: 'cpu',
      languageQuestion: question,
      detectedLanguage: question ? 'hi' : undefined,
      gpuFallback: mockFlag('gpu-fallback')
        ? 'Vulkan device lost; the run used the CPU.'
        : undefined,
      uncertainWindows: mockFlag('guard-fired') ? 1 : 0,
      windows: 2,
      timings: { analyzeMs: 120, decodeMs: 800, flowMs: 40 },
    };
  }

  async cancelTranscribe(jobId: string): Promise<void> {
    this.cancelledJobs.add(jobId);
  }

  async importSrt(
    text: string,
    name: string,
    language: string,
    sequenceId: string,
  ): Promise<Transcript> {
    if (!text.includes('-->')) {
      throw new Error('SRT has no timestamp lines');
    }
    const transcript = mockTranscript();
    transcript.source = 'srt';
    transcript.name = name;
    transcript.language = language;
    transcript.pack = '';
    const history = readJson<Transcript[]>(transcriptKey(sequenceId), []);
    writeJson(transcriptKey(sequenceId), [transcript, ...history].slice(0, 20));
    return transcript;
  }

  async listTranscripts(sequenceId: string): Promise<TranscriptList> {
    return {
      transcripts: readJson<Transcript[]>(transcriptKey(sequenceId), []),
      skipped: 0,
      unreadable: false,
    };
  }

  async openTranscript(sequenceId: string, id: string): Promise<Transcript> {
    const transcripts = readJson<Transcript[]>(transcriptKey(sequenceId), []);
    const transcript = transcripts.find((entry) => entry.id === id);
    if (!transcript) {
      throw Object.assign(new Error('transcript_missing'), {
        code: 'transcript_missing',
      });
    }
    return transcript;
  }

  async deleteTranscript(sequenceId: string, id: string): Promise<void> {
    const history = readJson<Transcript[]>(transcriptKey(sequenceId), []);
    writeJson(
      transcriptKey(sequenceId),
      history.filter((transcript) => transcript.id !== id),
    );
  }

  async renameTranscript(
    sequenceId: string,
    id: string,
    name: string,
  ): Promise<Transcript> {
    const history = readJson<Transcript[]>(transcriptKey(sequenceId), []);
    const next = history.map((transcript) =>
      transcript.id === id ? { ...transcript, name } : transcript,
    );
    writeJson(transcriptKey(sequenceId), next);
    return next.find((transcript) => transcript.id === id) ?? mockTranscript();
  }

  async saveTranscript(sequenceId: string, transcript: Transcript): Promise<void> {
    const history = readJson<Transcript[]>(transcriptKey(sequenceId), []);
    const next = [transcript, ...history.filter((entry) => entry.id !== transcript.id)];
    writeJson(transcriptKey(sequenceId), next.slice(0, 20));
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
      if (this.cancelled.has(id)) {
        this.cancelled.delete(id);
        throw new Error('download_cancelled');
      }
      handlers.onProgress({
        stage: percent === 100 ? 'verifying' : 'downloading',
        percent,
        message:
          percent === 100
            ? `Checking SHA-256 · file 1 of ${pack.files.length}`
            : `Downloading file 1 of ${pack.files.length}`,
      });
      if (!this.instant) {
        await new Promise((resolve) =>
          setTimeout(resolve, mockFlag('slow') ? 500 : 25),
        );
      }
    }
    this.cancelled.delete(id);
    const installed = readJson<string[]>('svaraflow.packs', []);
    if (!installed.includes(id)) installed.push(id);
    writeJson('svaraflow.packs', installed);
    return { id, state: 'installed', bytes: total, totalBytes: total };
  }

  async cancelPack(id: string): Promise<void> {
    this.cancelled.add(id);
  }

  async deletePack(id: string): Promise<void> {
    const installed = readJson<string[]>('svaraflow.packs', []);
    writeJson(
      'svaraflow.packs',
      installed.filter((entry) => entry !== id),
    );
  }

  async verifyPack(id: string): Promise<void> {
    const installed = readJson<string[]>('svaraflow.packs', []);
    if (!installed.includes(id)) {
      const error = new Error('the pack is not installed') as Error & { code: string };
      error.code = 'pack_missing';
      throw error;
    }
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

  async restore(backupId: string): Promise<void> {
    await invoke('restore_backup', { backupId });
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
      if (event.payload.jobId && event.payload.jobId !== request.jobId) return;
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
      if (event.payload.packId && event.payload.packId !== id) return;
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

/** True when the desktop shell is available. */
export function hasTauri(): boolean {
  return isTauri();
}

let shared: Bridge | null = null;

/** The bridge for this window; the mock is used only outside the desktop shell. */
export function bridge(): Bridge {
  if (!shared) {
    if (hasTauri()) {
      shared = new TauriBridge();
    } else {
      // MockBridge is a development and test double, never the product path.
      // A production web bundle without Tauri must fail loudly instead of
      // silently running the in-memory host.
      if (import.meta.env.PROD) {
        throw new Error('The SvaraFlow desktop bridge is unavailable in this build.');
      }
      shared = new MockBridge();
    }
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
