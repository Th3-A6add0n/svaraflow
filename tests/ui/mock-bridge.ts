/**
 * Deterministic in-memory bridge for UI tests and browser screenshots.
 *
 * This file is test code. Production `app/ui/src` contains no mock host,
 * editor, flow, silence, SRT or preset implementation.
 */

import silencePresets from '../../assets/presets/silence.json';
import captionPresets from '../../assets/presets/captions.json';
import packCatalog from '../../assets/packs.json';
import type {
  Bridge,
  PackDownloadHandlers,
  SilenceRunHandlers,
  TranscribeHandlers,
  TranscribeOutcome,
  TranscribeRequest,
} from '../../app/ui/src/bridge';
import type {
  AppInfo,
  AudioMap,
  Chunk,
  ClipSpec,
  DetectedHost,
  EditorCommand,
  EditorView,
  FlowResult,
  FlowSettings,
  HostConnection,
  InstalledPack,
  MemoryCheck,
  PackManifest,
  PresetBundle,
  PresetDocuments,
  ProgressInfo,
  Range,
  RestoreOutcome,
  RunRecord,
  RunReport,
  ScopeMode,
  ScopeSelection,
  SequenceInfo,
  SequenceUsage,
  Settings,
  SettingsLoad,
  SilenceResult,
  SilenceSettings,
  Transcript,
  TranscriptList,
  WaveformData,
  Word,
} from '../../app/ui/src/types';

const FRAME_MS = 10;
const MOCK_DURATION_MS = 90_000;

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
  nextId: number;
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

function clearLayout(chunk: Chunk): Chunk {
  chunk.lines = undefined;
  chunk.displayStartMs = undefined;
  chunk.displayEndMs = undefined;
  return chunk;
}

function freshChunkId(session: MockEditorSession): string {
  for (;;) {
    const id = `c${session.nextId}`;
    session.nextId += 1;
    if (!session.transcript.chunks.some((chunk) => chunk.id === id)) return id;
  }
}

function mockEditorCommand(session: MockEditorSession, command: EditorCommand): number {
  const snapshot = () => cloneTranscript(session.transcript);
  const record = (before: Transcript) => {
    session.undo.push(before);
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

  switch (command.kind) {
    case 'split': {
      const chunk = session.transcript.chunks[index];
      if (command.wordIndex <= 0 || command.wordIndex >= chunk.words.length) {
        throw new Error('transcript_invalid');
      }
      const before = snapshot();
      const rightId = freshChunkId(session);
      const left = clearLayout({
        ...chunk,
        words: chunk.words.slice(0, command.wordIndex),
        locked: true,
      });
      const right = clearLayout({
        ...chunk,
        id: rightId,
        words: chunk.words.slice(command.wordIndex),
        locked: true,
      });
      record(before);
      session.transcript.chunks.splice(index, 1, left, right);
      return 1;
    }
    case 'join': {
      const leftIndex = chunkIndex(command.leftId);
      const rightIndex = chunkIndex(command.rightId);
      if (leftIndex < 0 || rightIndex !== leftIndex + 1) {
        throw new Error('transcript_invalid');
      }
      const left = session.transcript.chunks[leftIndex];
      const right = session.transcript.chunks[rightIndex];
      if (left.hidden || right.hidden) throw new Error('transcript_invalid');
      const before = snapshot();
      const merged = clearLayout({
        ...left,
        words: [...left.words, ...right.words],
        locked: true,
      });
      record(before);
      session.transcript.chunks.splice(leftIndex, 2, merged);
      return 1;
    }
    case 'addWord': {
      const chunk = session.transcript.chunks[index];
      if (command.index > chunk.words.length) throw new Error('transcript_invalid');
      const previousEnd =
        command.index > 0
          ? chunk.words[command.index - 1].endMs
          : session.transcript.chunks
              .slice(0, index)
              .reverse()
              .find((entry) => entry.words.length > 0)?.words.at(-1)?.endMs ?? 0;
      const nextStart =
        command.index < chunk.words.length
          ? chunk.words[command.index].startMs
          : session.transcript.chunks
              .slice(index + 1)
              .find((entry) => entry.words.length > 0)?.words[0]?.startMs;
      let end: number;
      if (nextStart === undefined) {
        end = previousEnd + 200;
      } else {
        if (nextStart <= previousEnd) throw new Error('transcript_invalid');
        end = Math.min(previousEnd + 200, nextStart);
        if (end <= previousEnd) throw new Error('transcript_invalid');
      }
      const before = snapshot();
      const after = clearLayout({
        ...chunk,
        locked: true,
        words: [
          ...chunk.words.slice(0, command.index),
          { text: command.text, startMs: previousEnd, endMs: end, estimated: true },
          ...chunk.words.slice(command.index),
        ],
      });
      record(before);
      session.transcript.chunks[index] = after;
      return 1;
    }
    case 'removeWord': {
      const chunk = session.transcript.chunks[index];
      if (command.index >= chunk.words.length) throw new Error('transcript_invalid');
      const before = snapshot();
      const after = clearLayout({
        ...chunk,
        locked: true,
        words: chunk.words.filter((_, wordIndex) => wordIndex !== command.index),
      });
      record(before);
      if (after.words.length === 0) {
        session.transcript.chunks.splice(index, 1);
      } else {
        session.transcript.chunks[index] = after;
      }
      return 1;
    }
    case 'editWord': {
      const chunk = session.transcript.chunks[index];
      if (command.index >= chunk.words.length) throw new Error('transcript_invalid');
      if (chunk.words[command.index].text === command.text) return 1;
      const before = snapshot();
      const words = chunk.words.map((word, wordIndex) =>
        wordIndex === command.index ? { ...word, text: command.text } : word,
      );
      const after = { ...chunk, locked: true, lines: undefined, words };
      record(before);
      session.transcript.chunks[index] = after;
      return 1;
    }
    case 'findReplace': {
      if (!command.query) return 0;
      const before = snapshot();
      const escaped = command.query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const expression = new RegExp(escaped, command.matchCase ? 'g' : 'gi');
      let changed = 0;
      session.transcript.chunks = session.transcript.chunks.map((chunk) => {
        let touched = false;
        const words = chunk.words.map((word) => {
          const matches = word.text.match(expression);
          if (!matches) return word;
          changed += matches.length;
          touched = true;
          return { ...word, text: word.text.replace(expression, command.replacement) };
        });
        return touched ? { ...chunk, locked: true, lines: undefined, words } : chunk;
      });
      if (changed === 0) return 0;
      record(before);
      return changed;
    }
    case 'removePunctuation': {
      const punctuation = /[.,!?;:'"()[\]{}<>…—–\-।॥“”‘’`]/g;
      const before = snapshot();
      let changed = 0;
      session.transcript.chunks = session.transcript.chunks.map((chunk) => {
        let touched = false;
        const words = chunk.words.map((word) => {
          const next = word.text.replace(punctuation, '').trim();
          if (next === word.text) return word;
          changed += 1;
          touched = true;
          return { ...word, text: next };
        });
        return touched ? { ...chunk, locked: true, lines: undefined, words } : chunk;
      });
      if (changed === 0) return 0;
      record(before);
      return changed;
    }
    case 'splitByCharacters': {
      const delimiters = new Set(command.characters.replace(/\s/g, '').split(''));
      if (delimiters.size === 0) throw new Error('transcript_invalid');
      const original = session.transcript.chunks;
      const before = snapshot();
      const after: Chunk[] = [];
      let created = 0;
      for (const chunk of original) {
        const points: number[] = chunk.words
          .slice(0, -1)
          .map((word, wordIndex) => {
            const last = [...word.text.trimEnd()].at(-1);
            return last && delimiters.has(last) ? wordIndex + 1 : 0;
          })
          .filter((point) => point > 0);
        if (points.length === 0) {
          after.push(chunk);
          continue;
        }
        let from = 0;
        points.push(chunk.words.length);
        points.forEach((to, partIndex) => {
          if (to <= from) return;
          const id = partIndex === 0 ? chunk.id : freshChunkId(session);
          after.push(
            clearLayout({
              ...chunk,
              id,
              words: chunk.words.slice(from, to),
              locked: true,
            }),
          );
          if (partIndex > 0) created += 1;
          from = to;
        });
      }
      if (created === 0) return 0;
      record(before);
      session.transcript.chunks = after;
      return created;
    }
    case 'mergeNearby': {
      const gap = command.gapMs ?? 400;
      const before = snapshot();
      const merged: Chunk[] = [];
      let mergedAway = 0;
      let mergedInto: Chunk | null = null;
      for (const chunk of session.transcript.chunks) {
        const previous = merged[merged.length - 1];
        const distance =
          previous && previous.words.length > 0 && chunk.words.length > 0
            ? chunk.words[0].startMs - previous.words[previous.words.length - 1].endMs
            : Number.POSITIVE_INFINITY;
        const unlockedByThisMerge = previous === mergedInto;
        if (
          previous &&
          (!previous.locked || unlockedByThisMerge) &&
          !chunk.locked &&
          !previous.hidden &&
          !chunk.hidden &&
          previous.words.length > 0 &&
          chunk.words.length > 0 &&
          distance <= gap
        ) {
          previous.words = [...previous.words, ...chunk.words];
          previous.locked = true;
          clearLayout(previous);
          mergedAway += 1;
          mergedInto = previous;
        } else {
          merged.push({ ...chunk });
          mergedInto = null;
        }
      }
      if (mergedAway === 0) return 0;
      record(before);
      session.transcript.chunks = merged;
      return mergedAway;
    }
    case 'setHidden':
      record(snapshot());
      session.transcript.chunks[index].hidden = command.hidden;
      return 1;
    case 'setLocked':
      record(snapshot());
      session.transcript.chunks[index].locked = command.locked;
      return 1;
    case 'deleteChunk':
      record(snapshot());
      session.transcript.chunks.splice(index, 1);
      return 1;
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
      range.startMs + settings.marginAfterMs,
    );
    const end = Math.max(start, range.endMs - settings.marginBeforeMs);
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
  private readonly cancelledRunJobs = new Set<string>();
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
    return { connected: true, host: hosts[0], components: ['cep'] };
  }

  async onHostEvent(): Promise<() => void> {
    return () => undefined;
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
      videoTracks: mockFlag('no-tracks')
        ? []
        : [{ id: 'V1', name: 'V1 · Main', locked: false }],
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

  async sequenceUsage(): Promise<SequenceUsage> {
    const stored = readJson<Partial<SequenceUsage>>('svaraflow.mock-usage', {});
    return {
      containingCount: stored.containingCount ?? 0,
      scannedCount: stored.scannedCount ?? 0,
      capped: stored.capped ?? false,
      elapsedMs: stored.elapsedMs ?? 1,
    };
  }

  async silenceMemoryCheck(cuts: number): Promise<MemoryCheck> {
    if (mockFlag('memory-warning')) {
      return {
        warningNeeded: true,
        premiereRssMb: 12_288,
        projectedGrowthMb: cuts * 0.50,
        totalMb: 16_384,
        availableMb: 2_048,
      };
    }
    return {
      warningNeeded: false,
      premiereRssMb: 2_048,
      projectedGrowthMb: cuts * 0.50,
      totalMb: 16_384,
      availableMb: 8_192,
    };
  }

  protected runReport(
    status: RunReport['status'],
    overrides: Partial<RunReport> = {},
  ): RunReport {
    return {
      runId: `run-${Date.now()}`,
      status,
      sequenceId: 'mock-sequence',
      sequenceName: 'Podcast episode 12',
      restoreOffered: false,
      ranges: [],
      savedMs: 0,
      detectedDb: -40,
      thresholdFallback: false,
      decodeSource: 'decode',
      operations: 0,
      batchesTotal: 0,
      batchesApplied: 0,
      batchReports: [],
      expectedClips: 0,
      phases: [{ phase: 'report', elapsedMs: 900 }],
      memorySamples: [],
      memoryPrompts: 0,
      mbPerCut: 0.50,
      mbPerCutSource: 'measured-m5',
      wallMs: 900,
      ...overrides,
    };
  }

  private waitRunStep(ms: number): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, ms));
  }

  async silenceRun(
    jobId: string,
    request: { settings: SilenceSettings },
    handlers: SilenceRunHandlers,
  ): Promise<RunReport> {
    if (mockFlag('backup-failed')) {
      throw Object.assign(new Error('backup failed'), { code: 'backup_failed' });
    }
    if (mockFlag('disk-low')) {
      throw Object.assign(new Error('disk full'), { code: 'disk_full' });
    }
    const step = this.instant ? 20 : 90;
    handlers.onProgress({ jobId, stage: 'analysing', percent: 10 });
    await this.waitRunStep(step);
    if (this.cancelledRunJobs.has(jobId)) {
      return this.runReport('cancelled');
    }
    handlers.onProgress({ jobId, stage: 'backing_up', percent: 48 });
    await this.waitRunStep(step);
    const backupId = `backup-${Date.now()}`;
    handlers.onProgress({ jobId, stage: 'backed_up', percent: 49, backupId });
    await this.waitRunStep(step);
    if (this.cancelledRunJobs.has(jobId)) {
      return this.runReport('cancelled');
    }
    if (mockFlag('bridge-lost')) {
      handlers.onProgress({ jobId, stage: 'cutting', percent: 55, backupId });
      await this.waitRunStep(step);
      throw Object.assign(new Error('bridge lost'), { code: 'host_disconnected' });
    }
    const result = mockAnalyze(request.settings);
    handlers.onProgress({ jobId, stage: 'cutting', percent: 55, backupId });
    await this.waitRunStep(step);
    if (this.cancelledRunJobs.has(jobId)) {
      return this.runReport('cancelled', {
        backupId,
        restoreOffered: true,
        batchesApplied: 1,
      });
    }
    handlers.onProgress({ jobId, stage: 'transitions', percent: 88, backupId });
    await this.waitRunStep(step);
    handlers.onProgress({ jobId, stage: 'markers', percent: 92, backupId });
    handlers.onProgress({ jobId, stage: 'readBackVerify', percent: 96, backupId });
    handlers.onProgress({ jobId, stage: 'done', percent: 100, backupId });
    const runs = readJson<RunRecord[]>('svaraflow.runs', []);
    runs.unshift({
      id: `run-${Date.now()}`,
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId,
      at: nowIso(),
      savedMs: result.savedMs,
      restoreAvailable: true,
    });
    writeJson('svaraflow.runs', runs.slice(0, 20));
    return this.runReport('completed', {
      backupId,
      savedMs: result.savedMs,
      restoreOffered: false,
      batchesApplied: 1,
      batchesTotal: 1,
      expectedClips: 1,
    });
  }

  async cancelSilenceRun(jobId: string): Promise<void> {
    this.cancelledRunJobs.add(jobId);
  }

  async silenceMemoryChoice(): Promise<void> {
    return Promise.resolve();
  }

  async pendingRestore(): Promise<RunRecord | null> {
    return readJson<RunRecord | null>('svaraflow.pending-restore', null);
  }

  async dismissPendingRestore(): Promise<void> {
    localStorage.removeItem('svaraflow.pending-restore');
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

  async restore(backupId: string): Promise<RestoreOutcome> {
    if (mockFlag('bridge-lost')) {
      throw Object.assign(new Error('bridge still lost'), { code: 'host_disconnected' });
    }
    const runs = readJson<RunRecord[]>('svaraflow.runs', []);
    const matching = runs.find((run) => run.backupId === backupId);
    const previousSequenceId = matching?.sequenceId ?? 'mock-sequence';
    const sequenceId = mockFlag('restore-same-sequence')
      ? previousSequenceId
      : `${previousSequenceId}-restored`;
    writeJson(
      'svaraflow.runs',
      runs.map((run) =>
        run.backupId === backupId
          ? { ...run, restoreAvailable: false, sequenceId }
          : run.sequenceId === previousSequenceId
            ? { ...run, sequenceId }
            : run,
      ),
    );
    const pending = readJson<RunRecord | null>('svaraflow.pending-restore', null);
    if (pending?.backupId === backupId) {
      localStorage.removeItem('svaraflow.pending-restore');
    }
    const transcriptKeyOld = `${MOCK_TRANSCRIPT_PREFIX}${previousSequenceId || 'default'}`;
    const transcriptKeyNew = `${MOCK_TRANSCRIPT_PREFIX}${sequenceId || 'default'}`;
    if (sequenceId !== previousSequenceId) {
      const stored = localStorage.getItem(transcriptKeyOld);
      if (stored !== null) {
        localStorage.setItem(transcriptKeyNew, stored);
        localStorage.removeItem(transcriptKeyOld);
      }
    }
    return {
      rebuiltGraphics: 0,
      previousSequenceId,
      sequenceId,
      sequenceName: matching?.sequenceName ?? 'Podcast episode 12',
    };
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
      nextId: 1,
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
    const question = mockFlag('language-question') && !this.questionAsked;
    if (question) this.questionAsked = true;
    if (!question) {
      const history = readJson<Transcript[]>(transcriptKey(request.sequenceId), []);
      writeJson(transcriptKey(request.sequenceId), [transcript, ...history].slice(0, 20));
    }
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
