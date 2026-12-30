/**
 * Shared UI types mirroring the Rust schemas and the bridge protocol.
 *
 * Field names stay camelCase to match the JSON that crosses the Tauri and
 * WebSocket boundaries; screens never translate names.
 */

export interface Range {
  startMs: number;
  endMs: number;
}

export type Screen =
  | 'home'
  | 'first-run'
  | 'packs'
  | 'settings'
  | 'silences-sections'
  | 'silences-settings'
  | 'silences-run'
  | 'captions-sections'
  | 'captions-language'
  | 'captions-transcribing'
  | 'captions-settings'
  | 'gallery';

export type ScopeMode = 'entire' | 'inout' | 'selected';

export interface SequenceInfo {
  id: string;
  name: string;
  fps: number;
  width: number;
  height: number;
  tracks: AudioTrack[];
  videoTracks?: VideoTrack[];
  hasSequence: boolean;
}

export interface AudioTrack {
  id: string;
  name: string;
  locked: boolean;
  muted?: boolean;
}

export interface VideoTrack {
  id: string;
  name: string;
  locked: boolean;
  muted?: boolean;
}

export type TrackModeChoice = 'analyse' | 'follow' | 'untouched';

export interface TrackModeSelection {
  trackId: string;
  mode: TrackModeChoice;
}

export interface SilenceSelection {
  scope: ScopeMode;
  trackIds: string[];
  trackModes: TrackModeSelection[];
  ranges: Range[];
}

export interface ClipSpec {
  id: string;
  path: string;
  srcInMs: number;
  srcOutMs: number;
  timelineStartMs: number;
  speed: number;
  enabled: boolean;
  gainDb: number;
}

export interface AudioMap {
  durationMs: number;
  clips: ClipSpec[];
}

export interface ScopeSelection {
  mode: ScopeMode;
  ranges: Range[];
  trackIds: string[];
  selectedClipIds: string[];
}

export type HostStatus = 'ready' | 'needsSetup' | 'untested' | 'unsupported';

export interface DetectedHost {
  id: 'premiere' | 'resolve' | 'demo';
  name: string;
  version: string;
  status: HostStatus;
  note: string;
}

export interface HostCapabilities {
  qe: boolean;
  razor: boolean;
  addTransition: boolean;
  hostRender: boolean;
}

export interface HostConnection {
  connected: boolean;
  host: DetectedHost | null;
  capabilities?: HostCapabilities | null;
  components?: Array<'cep' | 'uxp'>;
}

export interface SilenceSettings {
  thresholdDb: number;
  auto: boolean;
  removeLongerThanMs: number;
  keepTalksLongerThanMs: number;
  marginBeforeMs: number;
  marginAfterMs: number;
  mode: 'remove';
}

export interface SilenceResult {
  keep: Range[];
  remove: Range[];
  savedMs: number;
  detectedDb: number;
  thresholdFallback: boolean;
  mode: 'remove';
}

export interface WavePeak {
  startMs: number;
  min: number;
  max: number;
}

export interface WaveformData {
  durationMs: number;
  peaks: WavePeak[];
  dbFrames: number[];
  frameMs: number;
}

export interface Word {
  text: string;
  startMs: number;
  endMs: number;
  estimated: boolean;
  confidence?: number;
}

export interface Chunk {
  id: string;
  words: Word[];
  hidden: boolean;
  locked: boolean;
  lines?: string[][];
  displayStartMs?: number;
  displayEndMs?: number;
}

export interface GuardEvent {
  windowStartMs: number;
  action: string;
}

export type TranscriptSource = 'generated' | 'srt';

export interface Transcript {
  id: string;
  name: string;
  source: TranscriptSource;
  language: string;
  pack: string;
  chunks: Chunk[];
  createdAt: string;
  guardEvents: GuardEvent[];
}

export interface TranscriptList {
  transcripts: Transcript[];
  skipped: number;
  unreadable: boolean;
}

export interface FlowSettings {
  style: 'follow_speech' | 'strict_chars';
  charsPerLine: number;
  lines: 1 | 2;
  lineGapPct: number;
  minGapBetweenCaptionsMs: number;
  maxWordsPerCaption: number;
  maxDurationMs: number;
  pauseMs: number;
  maxCps?: number;
  minDurationMs: number;
}

export interface FlowResult {
  chunks: Chunk[];
  lineGapPct: number;
  minGapBetweenCaptionsMs: number;
  maxCps?: number;
}

export interface CaptionBox {
  enabled: boolean;
  colorHex: string;
  padXPct: number;
  padYPct: number;
  opacityPct: number;
  radiusPct: number;
}

export interface CaptionStyle {
  font: { family: string; colorHex: string };
  animation: {
    enabled: boolean;
    highlight: { enabled: boolean; colorHex: string; advanced?: unknown };
    biggerFont: boolean;
    floating: boolean;
    box: CaptionBox;
  };
  transition: { enabled: boolean; zoomIn: boolean; blurIn: boolean };
  format: {
    removePunctuation: boolean;
    uppercase: boolean;
    italic: boolean;
    glow: boolean;
  };
  outline: { enabled: boolean; colorHex: string; thicknessPx: number };
  box: CaptionBox;
  layout: {
    fontSizePx: number;
    lines: number;
    maxWidthPct: number;
    yPct: number;
    safeZones: string[];
    showBorders: boolean;
  };
}

export interface Preset<T> {
  id: string;
  name: string;
  builtin: boolean;
  value: T;
  schemaVersion: number;
}

export interface PresetBundle<T> {
  kind: string;
  schemaVersion: number;
  defaultId?: string;
  presets: Preset<T>[];
}

export interface PresetDocuments {
  silence: PresetBundle<{
    removeLongerThanMs: number;
    keepTalksLongerThanMs: number;
    marginBeforeMs: number;
    marginAfterMs: number;
  }>;
  captions: PresetBundle<CaptionStyle>;
}

export type EditorCommand =
  | { kind: 'split'; chunkId: string; wordIndex: number }
  | { kind: 'join'; leftId: string; rightId: string }
  | { kind: 'addWord'; chunkId: string; index: number; text: string }
  | { kind: 'removeWord'; chunkId: string; index: number }
  | { kind: 'editWord'; chunkId: string; index: number; text: string }
  | { kind: 'findReplace'; query: string; replacement: string; matchCase: boolean }
  | { kind: 'removePunctuation' }
  | { kind: 'splitByCharacters'; characters: string }
  | { kind: 'mergeNearby'; gapMs?: number }
  | { kind: 'setHidden'; chunkId: string; hidden: boolean }
  | { kind: 'setLocked'; chunkId: string; locked: boolean }
  | { kind: 'deleteChunk'; chunkId: string }
  | { kind: 'rename'; name: string }
  | { kind: 'undo' }
  | { kind: 'redo' };

export interface EditorView {
  sessionId: string;
  transcript: Transcript;
  canUndo: boolean;
  canRedo: boolean;
  undoLen: number;
  changed: number;
}

export interface Settings {
  schemaVersion: number;
  reduceMotion: boolean;
  compute: { backend: 'auto' | 'gpu' | 'cpu'; threads?: number };
  models: { autoDownload: boolean; selectedPacks: string[]; modelFolder?: string };
  updateCheck: boolean;
  presetsFolder?: string;
  firstRunComplete: boolean;
  lastScreen?: string;
  updatePromptDismissed: boolean;
  acknowledgedUntestedHosts: string[];
}

export interface SettingsLoad {
  settings: Settings;
  recovered: boolean;
  path: string;
}

export interface AppInfo {
  version: string;
  settingsPath: string;
  platform: string;
  gpuBuilt: boolean;
  presetsFolder: string;
}

export type PackKind = 'speech' | 'vad' | 'font';

export interface PackFile {
  url: string;
  size: number;
  sha256: string;
}

export interface PackManifest {
  id: string;
  name: string;
  kind: PackKind;
  engine: 'whisper_cpp' | 'onnx_runtime';
  files: PackFile[];
  license: { name: string; text: string; url?: string };
  attribution: string;
  languages: string[];
  minimumHardware: { ramMb: number; vramMb?: number; diskMb: number };
  default: boolean;
}

export interface InstalledPack {
  id: string;
  state: 'installed' | 'missing' | 'downloading';
  bytes: number;
  totalBytes: number;
}

export interface TrackLockState {
  track: { kind: 'video' | 'audio'; index: number };
  locked: boolean;
}

export interface TrackMuteState {
  track: { kind: 'video' | 'audio'; index: number };
  muted: boolean;
}

export interface RunRecord {
  id: string;
  kind: 'silence' | 'captions';
  sequenceName: string;
  sequenceId?: string;
  backupId: string;
  backupSequenceId?: string;
  sequenceBinPath?: string;
  restoreBaseline?: unknown;
  at: string;
  savedMs?: number;
  restoreAvailable: boolean;
  originalLocks?: TrackLockState[];
  originalMuted?: TrackMuteState[];
  restoreStep?: string;
}

export interface RestoreOutcome {
  rebuiltGraphics: number;
  previousSequenceId?: string;
  sequenceId?: string;
  sequenceName?: string;
}

export type RunStatus =
  | 'completed'
  | 'noChanges'
  | 'cancelled'
  | 'failed'
  | 'timedOut'
  | 'memoryStopped';

export interface SilenceRunRequest {
  scope: ScopeMode;
  trackModes: TrackModeSelection[];
  settings: SilenceSettings;
  batchRangeLimit?: number;
}

export interface RunProgressInfo {
  jobId: string;
  stage: string;
  percent: number;
  message?: string | null;
  batchIndex?: number | null;
  backupId?: string | null;
}

export interface MemoryPrompt {
  sample: { totalMb: number; availableMb: number; premiereRssMb?: number | null };
  nextBatchIndex: number;
  message: string;
}

export interface MemoryCheck {
  warningNeeded: boolean;
  premiereRssMb?: number | null;
  projectedGrowthMb: number;
  totalMb: number;
  availableMb: number;
}

export interface SequenceUsage {
  containingCount: number;
  scannedCount: number;
  capped: boolean;
  elapsedMs: number;
}

export interface RunReport {
  runId: string;
  status: RunStatus;
  errorCode?: string;
  errorMessage?: string;
  sequenceId: string;
  sequenceName: string;
  backupId?: string;
  backupSequenceName?: string;
  backupSequenceId?: string;
  sequenceBinPath?: string;
  restoreBaseline?: unknown;
  restoreOffered: boolean;
  ranges: Array<{ start: string; end: string }>;
  savedMs: number;
  detectedDb: number;
  thresholdFallback: boolean;
  decodeSource: string;
  cutPath?: 'uxp' | 'fallback';
  operations: number;
  batchesTotal: number;
  batchesApplied: number;
  uxpBatchRetries?: number;
  batchReports: unknown[];
  transitionsReport?: unknown;
  markersReport?: unknown;
  expectedClips: number;
  verification?: unknown;
  markersMatch?: boolean;
  transitionsMatch?: boolean;
  phases: Array<{ phase: string; elapsedMs: number }>;
  memorySamples: unknown[];
  memoryPrompts: number;
  mbPerCut: number;
  mbPerCutSource: string;
  wallMs: number;
}

export interface ProgressInfo {
  stage: string;
  percent: number;
  message?: string;
  etaMs?: number;
  detail?: string;
  jobId?: string;
  packId?: string;
  backend?: 'cpu' | 'gpu';
}

export interface JobHandle {
  cancel: () => void;
}
