import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Download,
  FolderOpen,
  Lock,
  Pause,
  Play,
  Plus,
  RotateCcw,
  Scissors,
  Upload,
  Volume2,
} from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { RunJournalBanner } from '../RunJournalBanner';
import { describeError } from '../errors';
import { formatDuration, formatSaved, percentSaved } from '../format';
import { readTextFile } from '../file';
import { COPY, hostDifference, restoreNotice, stateCopy } from '../strings';
import {
  absoluteRemovals,
  advancePlayhead,
  marginBands,
  mergeAnalyses,
} from '../timeline';
import type {
  ClipSpec,
  MemoryCheck,
  MemoryPrompt,
  Preset,
  PresetDocuments,
  Range,
  RunProgressInfo,
  RunRecord,
  RunReport,
  ScopeMode,
  SequenceInfo,
  SequenceUsage,
  SilenceResult,
  SilenceSettings,
  SilenceRunRequest,
  TrackModeChoice,
  TrackModeSelection,
  WaveformData,
} from '../types';
import {
  Banner,
  Button,
  Card,
  Chip,
  Modal,
  NumberField,
  Progress,
  RangeStrip,
  SegmentedControl,
  Slider,
  Toggle,
  TrackRow,
  WaveformView,
} from '../ui';

type SilenceTiming = PresetDocuments['silence']['presets'][number]['value'];

const SPEEDS = [1, 1.2, 1.5, 1.7, 2];

const DEFAULT_TIMING: SilenceTiming = {
  removeLongerThanMs: 50,
  keepTalksLongerThanMs: 50,
  marginBeforeMs: 50,
  marginAfterMs: 50,
};

function defaultSettings(timing: SilenceTiming = DEFAULT_TIMING): SilenceSettings {
  return {
    thresholdDb: -40,
    auto: true,
    ...timing,
    mode: 'remove',
  };
}

type HostTrack = {
  id: string;
  name: string;
  locked: boolean;
  kind: 'video' | 'audio';
};

function allHostTracks(sequence: SequenceInfo | null): HostTrack[] {
  if (!sequence) return [];
  return [
    ...(sequence.videoTracks ?? []).map((track) => ({
      id: track.id,
      name: track.name,
      locked: track.locked,
      kind: 'video' as const,
    })),
    ...sequence.tracks.map((track) => ({
      id: track.id,
      name: track.name,
      locked: track.locked,
      kind: 'audio' as const,
    })),
  ];
}

function defaultTrackMode(track: HostTrack): TrackModeChoice {
  if (track.locked) return 'untouched';
  return track.kind === 'video' ? 'follow' : 'analyse';
}

function defaultModeMap(tracks: HostTrack[]): Record<string, TrackModeChoice> {
  const modes: Record<string, TrackModeChoice> = {};
  for (const track of tracks) modes[track.id] = defaultTrackMode(track);
  return modes;
}

function effectiveTrackMode(
  track: HostTrack,
  modes: Record<string, TrackModeChoice>,
): TrackModeChoice {
  if (track.locked) return 'untouched';
  return modes[track.id] ?? defaultTrackMode(track);
}

function normaliseTrackModes(
  tracks: HostTrack[],
  modes: Record<string, TrackModeChoice>,
): TrackModeSelection[] {
  return tracks.map((track) => ({
    trackId: track.id,
    mode: effectiveTrackMode(track, modes),
  }));
}

export function Silences({ step }: { step: 'sections' | 'settings' }) {
  return step === 'sections' ? <SectionsStep /> : <SettingsStep />;
}

function SectionsStep() {
  const {
    sequence,
    hostConnection,
    refreshHosts,
    notify,
    navigate,
    restoreBackup,
    setSilenceSelection,
  } = useApp();
  const [scope, setScope] = useState<ScopeMode | null>(null);
  const tracks = useMemo(() => allHostTracks(sequence), [sequence]);
  const [trackModes, setTrackModes] = useState<Record<string, TrackModeChoice>>(() =>
    defaultModeMap(allHostTracks(sequence)),
  );
  const [available, setAvailable] = useState<{
    ranges: Range[];
    trackIds: string[];
  } | null>(null);
  const [checking, setChecking] = useState(false);
  const [scopeIssue, setScopeIssue] = useState<'emptyScope' | null>(null);
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [restoring, setRestoring] = useState<string | null>(null);

  useEffect(() => {
    void bridge().runHistory().then(setRuns);
  }, []);

  const trackSignature = tracks.map((track) => track.id).join('|');
  useEffect(() => {
    setTrackModes(defaultModeMap(tracks));
    // Reset modes only when the sequence or its track list changes.
  }, [sequence?.id, trackSignature]);

  useEffect(() => {
    setAvailable(null);
    setScopeIssue(null);
    if (!scope) return;
    let alive = true;
    setChecking(true);
    void (async () => {
      try {
        const selection = await bridge().scopeGet(scope);
        if (!alive) return;
        if (selection.ranges.length === 0 || selection.trackIds.length === 0) {
          setScopeIssue('emptyScope');
          notify(COPY.silences.theHostReturnedNoSelectedRange, 'warning');
          return;
        }
        const map = await bridge().audioMap(selection.trackIds);
        if (!alive) return;
        if (map.clips.length === 0) {
          setScopeIssue('emptyScope');
          notify(COPY.silences.theSelectedTracksHaveNoAudio, 'warning');
          return;
        }
        setAvailable({ ranges: selection.ranges, trackIds: selection.trackIds });
      } catch (error) {
        if (alive) notify(`Scope check failed: ${describeError(error)}`, 'error');
      } finally {
        if (alive) setChecking(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, [scope, notify]);

  const modeFor = (track: HostTrack) => effectiveTrackMode(track, trackModes);
  const analyseAudioIds = tracks
    .filter(
      (track) =>
        track.kind === 'audio' &&
        !track.locked &&
        modeFor(track) === 'analyse',
    )
    .map((track) => track.id);
  const locked = tracks.some((track) => track.locked);
  const noTracks = sequence !== null && sequence.tracks.length === 0;
  const availableTrackIds = new Set(available?.trackIds ?? []);
  const selectedAvailable = analyseAudioIds.filter((id) => availableTrackIds.has(id));
  const canValidate =
    sequence !== null && scope !== null && available !== null && selectedAvailable.length > 0;
  const selectedDuration = available
    ? available.ranges.reduce(
        (total, range) => total + (range.endMs - range.startMs),
        0,
      )
    : 0;

  const validate = async () => {
    if (!sequence || !scope || !available || selectedAvailable.length === 0) return;
    setSilenceSelection({
      scope,
      trackIds: selectedAvailable,
      trackModes: normaliseTrackModes(tracks, trackModes),
      ranges: available.ranges,
    });
    navigate('silences-settings');
  };

  const clearSelection = () => {
    setTrackModes(
      Object.fromEntries(
        tracks.map((track) => [
          track.id,
          track.locked ? 'untouched' : 'follow',
        ]),
      ),
    );
  };

  const restore = async (run: RunRecord) => {
    setRestoring(run.id);
    try {
      const outcome = await restoreBackup(run.backupId);
      setRuns(await bridge().runHistory());
      notify(
        restoreNotice(
          `${COPY.silences.restoredSequence}${run.sequenceName}.`,
          outcome,
        ),
        'success',
      );
    } catch (error) {
      notify(`${COPY.silences.restoreFailed}${describeError(error)}`, 'error');
    } finally {
      setRestoring(null);
    }
  };

  const restorableRun = runs.find((run) => run.restoreAvailable);

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">{COPY.silences.silencesSections}</h1>
          <p className="page-subtitle">
            {COPY.silences.chooseWhereToAnalyseAndWhich}</p>
        </div>
      </header>

      <RunJournalBanner
        onRestored={() => {
          void bridge().runHistory().then(setRuns);
        }}
      />

      {!hostConnection.connected ? (
        <Banner
          kind="warning"
          title={COPY.silences.noHostConnected}
          action={
            restorableRun ? (
              <Button
                variant="secondary"
                loading={restoring === restorableRun.id}
                onClick={() => void restore(restorableRun)}
              >
                {COPY.silences.restoreBackup}</Button>
            ) : undefined
          }
        >
          {stateCopy('noHost')}</Banner>
      ) : null}
      {!sequence ? (
        <Banner
          kind="warning"
          title={COPY.silences.noSequenceOpen}
          action={
            <Button variant="secondary" onClick={() => void refreshHosts()}>
              {COPY.silences.reCheck}</Button>
          }
        >
          {stateCopy('noSequence')}
        </Banner>
      ) : (
        <p className="flow-meta">{hostDifference(hostConnection.host?.id)}</p>
      )}

      <Card title={COPY.silences.scope} help={COPY.silences.theScopeDecidesWhichTimeRanges}>
        <SegmentedControl<ScopeMode>
          label={COPY.silences.scope}
          value={scope}
          options={[
            { value: 'entire', label: COPY.silences.entireTimeline },
            { value: 'inout', label: COPY.silences.inOutPoints },
            { value: 'selected', label: COPY.silences.selectedClips },
          ]}
          onChange={setScope}
        />
        <p className="flow-meta">
          {noTracks
            ? stateCopy('noTracks')
            : scope === null
            ? COPY.silences.chooseOneOfTheThreeScopes
            : checking
              ? COPY.silences.checkingTheHostSelection
              : scopeIssue
                ? stateCopy(scopeIssue)
              : available
                ? `${formatDuration(selectedDuration)} selected in ${
                    available.ranges.length > 1
                      ? `${available.ranges.length} ranges`
                      : scope === 'entire'
                        ? COPY.silences.theEntireTimeline
                        : scope === 'inout'
                          ? COPY.silences.theInOutRange
                          : COPY.silences.theSelectedClips
                  }`
                : COPY.silences.noRangeOrAudioWasFound}
        </p>
        <div className="flow-legend" aria-label={COPY.silences.trackLegend}>
          <span><i className="legend-swatch legend-swatch--analysed" /> {COPY.silences.analysed}</span>
          <span><i className="legend-swatch legend-swatch--affected" /> {COPY.silences.followed}</span>
          <span><i className="legend-swatch legend-swatch--ignored" /> {COPY.silences.untouched}</span>
        </div>
        <div className="track-list">
          {tracks.map((track, index) => {
            const mode = modeFor(track);
            return (
              <TrackRow
                key={track.id}
                name={track.name}
                kind={track.kind}
                mode={mode}
                locked={track.locked}
                seed={index + 1}
                affected={!track.locked && (mode === 'analyse' || mode === 'follow')}
                onModeChange={(next) =>
                  setTrackModes((current) => ({ ...current, [track.id]: next }))
                }
              />
            );
          })}
          {tracks.length === 0 ? (
            <p className="flow-meta">{COPY.silences.noAudioTracksWereReturnedBy}</p>
          ) : null}
        </div>
        <div className="flow-row">
          <Button
            variant="ghost"
            onClick={clearSelection}
            disabled={analyseAudioIds.length === 0}
          >
            {COPY.silences.clearSelection}</Button>
          {locked ? (
            <span className="flow-warning">
              <Lock size={14} strokeWidth={1.75} aria-hidden="true" />
              {stateCopy('lockedTracks')}</span>
          ) : null}
        </div>
      </Card>

      {runs.length > 0 ? (
        <Card title={COPY.silences.previousRuns} help={COPY.silences.backupsStayInTheHostBin}>
          <ul className="run-list">
            {runs.slice(0, 5).map((run) => (
              <li key={run.id} className="run-list__item">
                <div>
                  <strong>{run.sequenceName}</strong>
                  <span className="flow-meta">
                    {run.kind === 'silence' ? COPY.silences.silences : COPY.silences.captions} · {new Date(run.at).toLocaleString()}
                  </span>
                </div>
                <Button
                  variant="secondary"
                  loading={restoring === run.id}
                  disabled={!run.restoreAvailable}
                  onClick={() => void restore(run)}
                >
                  <RotateCcw size={16} strokeWidth={1.75} aria-hidden="true" />
                  {COPY.silences.restore}</Button>
              </li>
            ))}
          </ul>
        </Card>
      ) : null}

      <footer className="flow-actions">
        <span className={`flow-actions__hint ${canValidate ? '' : 'is-warning'}`}>
          {canValidate ? COPY.silences.readyToPreviewTheCuts : COPY.silences.pleaseDefineAudioSections}
        </span>
        <RangeStrip durationMs={90_000} range={null} />
        <Button variant="primary" disabled={!canValidate} onClick={() => void validate()}>
          {COPY.silences.validateSections}</Button>
      </footer>
    </main>
  );
}

function SettingsStep() {
  const {
    sequence,
    hostConnection,
    silenceSelection,
    navigate,
    notify,
    restoreBackup,
  } = useApp();
  const tracks = useMemo(() => allHostTracks(sequence), [sequence]);
  const defaultModes = defaultModeMap(tracks);
  const selection = silenceSelection ?? {
    scope: 'entire' as ScopeMode,
    trackIds: tracks
      .filter(
        (track) =>
          track.kind === 'audio' && !track.locked && defaultTrackMode(track) === 'analyse',
      )
      .map((track) => track.id),
    trackModes: normaliseTrackModes(tracks, defaultModes),
    ranges: [] as Range[],
  };
  const ranges = selection.ranges;
  const baseStart = ranges[0]?.startMs ?? 0;
  const baseEnd = ranges[ranges.length - 1]?.endMs ?? 0;
  const span = Math.max(1, baseEnd - baseStart);

  const [settings, setSettings] = useState<SilenceSettings>(defaultSettings());
  const [result, setResult] = useState<SilenceResult | null>(null);
  const [wave, setWave] = useState<WaveformData | null>(null);
  const [clips, setClips] = useState<ClipSpec[]>([]);
  const [analysisMs, setAnalysisMs] = useState(0);
  const [presets, setPresets] = useState<PresetDocuments['silence'] | null>(null);
  const [presetId, setPresetId] = useState('jumpy');
  const [customPresets, setCustomPresets] = useState<Preset<SilenceTiming>[]>([]);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [skipSilences, setSkipSilences] = useState(false);
  const [playhead, setPlayhead] = useState(0);
  const [runOpen, setRunOpen] = useState(false);
  const [guard, setGuard] = useState<
    | { kind: 'usage'; usage: SequenceUsage }
    | { kind: 'memory'; check: MemoryCheck }
    | { kind: 'dialog' }
    | null
  >(null);
  const [checkingCut, setCheckingCut] = useState(false);
  const [finished, setFinished] = useState<{
    savedMs: number;
    elapsedMs: number;
    backupId: string;
  } | null>(null);
  const [restored, setRestored] = useState(false);
  const [analysedKey, setAnalysedKey] = useState('');
  const fileInput = useRef<HTMLInputElement>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const toggleRef = useRef<() => void>(() => undefined);
  const trackKey = selection.trackIds.join('|');
  const rangeKey = ranges
    .map((range) => `${range.startMs}-${range.endMs}`)
    .join(',');
  const settingsKey = JSON.stringify(settings);
  const currentKey = `${trackKey}|${rangeKey}|${settingsKey}`;
  const duration = span;

  useEffect(() => {
    void (async () => {
      const presetsDoc = await bridge().bundledPresets();
      setPresets(presetsDoc.silence);
      try {
        const user = await bridge().presetUserLoad<SilenceTiming>('silence');
        setCustomPresets(
          user.presets.map((preset) => ({ ...preset, builtin: false })),
        );
      } catch (error) {
        notify(`Presets could not be loaded: ${describeError(error)}`, 'error');
      }
      const defaultPreset =
        presetsDoc.silence.presets.find(
          (preset) => preset.id === presetsDoc.silence.defaultId,
        ) ?? presetsDoc.silence.presets[0];
      if (defaultPreset) {
        setPresetId(defaultPreset.id);
        setSettings((current) => ({
          ...current,
          ...defaultPreset.value,
        }));
      }
    })();
  }, []);

  useEffect(() => {
    let alive = true;
    void (async () => {
      try {
        const map = await bridge().audioMap(selection.trackIds);
        if (!alive) return;
        setClips(map.clips);
        if (map.clips.length === 0) {
          setWave(null);
          setResult(null);
          notify(COPY.silences.theSelectedTracksHaveNoAudio, 'warning');
          return;
        }
        const range = ranges.length
          ? { startMs: baseStart, endMs: Math.max(baseStart + 1, baseEnd) }
          : { startMs: 0, endMs: map.durationMs };
        const next = await bridge().waveformMap(map.clips, range, 20);
        if (alive) setWave(next);
      } catch (error) {
        if (!alive) return;
        setWave(null);
        setResult(null);
        setClips([]);
        notify(`The waveform could not be drawn: ${describeError(error)}`, 'error');
      }
    })();
    // The key changes only when the selected tracks or ranges change.
    return () => {
      alive = false;
    };
  }, [trackKey, rangeKey]);

  useEffect(() => {
    if (clips.length === 0 || ranges.length === 0) {
      setResult(null);
      setAnalysedKey('');
      return;
    }
    let alive = true;
    const timer = window.setTimeout(async () => {
      const started = performance.now();
      try {
        const parts = [];
        for (const range of ranges) {
          const next = await bridge().analyzeSilenceMap(clips, range, settings);
          parts.push({ result: next, startMs: range.startMs });
        }
        if (!alive) return;
        setResult(mergeAnalyses(parts));
        setAnalysedKey(currentKey);
        setAnalysisMs(performance.now() - started);
      } catch (error) {
        if (!alive) return;
        setResult(null);
        setAnalysedKey('');
        notify(`Analysis failed: ${describeError(error)}`, 'error');
      }
    }, 80);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [clips, rangeKey, settingsKey, currentKey]);

  const togglePlay = async () => {
    if (playing) {
      audioRef.current?.pause();
      setPlaying(false);
      return;
    }
    if (playhead >= duration) setPlayhead(0);
    if (!audioRef.current && clips.length > 0) {
      try {
        const url = await bridge().playbackUrl(clips, {
          startMs: baseStart,
          endMs: Math.max(baseStart + 1, baseEnd),
        });
        if (url) {
          const audio = new Audio(url);
          audio.preload = 'auto';
          audio.playbackRate = speed;
          audioRef.current = audio;
        }
      } catch (error) {
        notify(`Playback failed: ${describeError(error)}`, 'error');
        setPlaying(false);
        return;
      }
    }
    if (audioRef.current) {
      audioRef.current.currentTime = (playhead >= duration ? 0 : playhead) / 1000;
      audioRef.current.playbackRate = speed;
      try {
        await audioRef.current.play();
      } catch (error) {
        notify(`Playback could not start: ${describeError(error)}`, 'error');
        setPlaying(false);
        return;
      }
    }
    setPlaying(true);
  };

  const seek = (ms: number) => {
    const next = Math.max(0, Math.min(duration, ms));
    setPlayhead(next);
    if (audioRef.current) audioRef.current.currentTime = next / 1000;
  };

  useEffect(() => {
    if (!playing) return;
    const audio = audioRef.current;
    const removals = skipSilences && result ? result.remove : [];
    const step = 50 * speed;
    const timer = window.setInterval(() => {
      if (audio) {
        let next = audio.currentTime * 1000;
        const advanced = advancePlayhead(next, step, removals, duration);
        if (advanced !== next + step) {
          audio.currentTime = advanced / 1000;
          next = advanced;
        }
        if (audio.ended || next >= duration) {
          audio.pause();
          audio.currentTime = 0;
          setPlaying(false);
          setPlayhead(0);
          return;
        }
        setPlayhead(next);
        return;
      }
      setPlayhead((current) => {
        const next = advancePlayhead(current, step, removals, duration);
        if (next >= duration) {
          setPlaying(false);
          return 0;
        }
        return next;
      });
    }, 50);
    return () => window.clearInterval(timer);
  }, [playing, speed, skipSilences, result, duration]);

  useEffect(() => {
    if (audioRef.current) audioRef.current.playbackRate = speed;
  }, [speed]);

  toggleRef.current = () => void togglePlay();

  useEffect(() => {
    audioRef.current?.pause();
    audioRef.current = null;
    setPlaying(false);
    setPlayhead(0);
  }, [trackKey, rangeKey]);

  useEffect(() => {
    return () => {
      audioRef.current?.pause();
      audioRef.current = null;
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const tag = target?.tagName;
      if (
        tag === 'INPUT' ||
        tag === 'TEXTAREA' ||
        tag === 'SELECT' ||
        tag === 'BUTTON' ||
        tag === 'A' ||
        document.querySelector('[role="dialog"]')
      ) {
        return;
      }
      if (event.code === 'Space') {
        event.preventDefault();
        toggleRef.current();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const allPresets = useMemo(
    () => [...(presets?.presets ?? []), ...customPresets],
    [presets, customPresets],
  );

  const displayPresets = useMemo(() => {
    if (presetId !== 'custom') return allPresets;
    const custom: Preset<SilenceTiming> = {
      id: 'custom',
      name: 'Custom',
      builtin: false,
      schemaVersion: 1,
      value: {
        removeLongerThanMs: settings.removeLongerThanMs,
        keepTalksLongerThanMs: settings.keepTalksLongerThanMs,
        marginBeforeMs: settings.marginBeforeMs,
        marginAfterMs: settings.marginAfterMs,
      },
    };
    return [...allPresets, custom];
  }, [allPresets, presetId, settings]);

  const requestAnalysis = (next: SilenceSettings) => {
    setSettings(next);
  };

  const changeTiming = (patch: Partial<SilenceTiming>) => {
    setPresetId('custom');
    requestAnalysis({ ...settings, ...patch });
  };

  const applyPreset = (preset: Preset<SilenceTiming>) => {
    setPresetId(preset.id);
    requestAnalysis({ ...settings, ...preset.value });
  };

  const persistCustom = async (next: Preset<SilenceTiming>[]) => {
    await bridge().presetUserSave('silence', {
      kind: 'silence',
      schemaVersion: 1,
      presets: next,
    });
  };

  const addCustomPreset = () => {
    const preset: Preset<SilenceTiming> = {
      id: `custom-${Date.now()}`,
      name: `Custom ${customPresets.length + 1}`,
      builtin: false,
      schemaVersion: 1,
      value: {
        removeLongerThanMs: settings.removeLongerThanMs,
        keepTalksLongerThanMs: settings.keepTalksLongerThanMs,
        marginBeforeMs: settings.marginBeforeMs,
        marginAfterMs: settings.marginAfterMs,
      },
    };
    const next = [...customPresets, preset];
    setCustomPresets(next);
    setPresetId(preset.id);
    void persistCustom(next)
      .then(() => notify(`${preset.name} saved.`, 'success'))
      .catch((error) => notify(`Preset save failed: ${describeError(error)}`, 'error'));
  };

  const importPresets = async (file: File) => {
    try {
      const text = await readTextFile(file);
      const bundle = await bridge().presetImport<SilenceTiming>('silence', text);
      const imported = bundle.presets.map((preset) => ({
        ...preset,
        builtin: false,
      }));
      const byId = new Map(customPresets.map((preset) => [preset.id, preset]));
      for (const preset of imported) {
        byId.set(preset.id, preset);
      }
      const next = [...byId.values()];
      setCustomPresets(next);
      await persistCustom(next);
      notify(`Imported ${imported.length} preset${imported.length === 1 ? '' : 's'}.`, 'success');
    } catch (error) {
      notify(`Preset import failed: ${describeError(error)}`, 'error');
    }
  };

  const exportPresets = async () => {
    const bundle: PresetDocuments['silence'] = {
      kind: 'silence',
      schemaVersion: 1,
      defaultId: customPresets.some((preset) => preset.id === presetId)
        ? presetId
        : undefined,
      presets: customPresets,
    };
    try {
      const text = await bridge().presetExport('silence', bundle);
      const blob = new Blob([text], {
        type: 'application/json',
      });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = 'svaraflow-silence-presets.json';
      anchor.click();
      URL.revokeObjectURL(url);
    } catch (error) {
      notify(`Preset export failed: ${describeError(error)}`, 'error');
    }
  };

  const remove = result?.remove ?? [];
  const margins = marginBands(remove, settings, duration);
  const hostRemovals = absoluteRemovals(remove, baseStart);
  const range = { startMs: 0, endMs: duration };
  const stale = analysedKey !== currentKey;
  const percent = result ? percentSaved(result.savedMs, duration) : 0;
  const lockedSelected = tracks.some((track) => track.locked);
  const capabilities = hostConnection.capabilities;
  const qeMissing =
    hostConnection.host?.id === 'premiere' &&
    capabilities != null &&
    (!capabilities.qe || !capabilities.razor || !capabilities.addTransition);
  const modeMap: Record<string, TrackModeChoice> = {};
  for (const entry of selection.trackModes ?? []) {
    modeMap[entry.trackId] = entry.mode;
  }
  const runRequest: SilenceRunRequest = {
    scope: selection.scope,
    trackModes: normaliseTrackModes(tracks, modeMap),
    settings,
  };
  const checkMemoryThenRun = async (cuts: number) => {
    const check = await bridge().silenceMemoryCheck(cuts);
    if (check.warningNeeded) {
      setGuard({ kind: 'memory', check });
      return;
    }
    setGuard(null);
    setRunOpen(true);
  };
  const handlePrepareCutError = (error: unknown) => {
    const code = (error as { code?: string } | null)?.code;
    if (code === 'host_timeout') {
      setGuard({ kind: 'dialog' });
      return;
    }
    notify(`${COPY.silences.prepareCutFailed}${describeError(error)}`, 'error');
  };
  const startCut = async () => {
    if (!sequence || hostRemovals.length === 0 || qeMissing || checkingCut) return;
    setCheckingCut(true);
    try {
      const pending = await bridge().pendingRestore();
      if (pending && pending.sequenceId === sequence.id) {
        notify(COPY.silences.restoreRequired, 'warning');
        return;
      }
      const usage = await bridge().sequenceUsage(sequence.id, sequence.name);
      if (usage.containingCount > 0) {
        setGuard({ kind: 'usage', usage });
        return;
      }
      await checkMemoryThenRun(hostRemovals.length);
    } catch (error) {
      handlePrepareCutError(error);
    } finally {
      setCheckingCut(false);
    }
  };
  const confirmUsage = async () => {
    setCheckingCut(true);
    try {
      await checkMemoryThenRun(hostRemovals.length);
    } catch (error) {
      handlePrepareCutError(error);
    } finally {
      setCheckingCut(false);
    }
  };
  const memoryWarningText = (check: MemoryCheck) =>
    COPY.silences.memoryWarningTemplate
      .replace('{current}', ((check.premiereRssMb ?? 0) / 1024).toFixed(1))
      .replace('{growth}', (check.projectedGrowthMb / 1024).toFixed(1));

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">{COPY.silences.silencesSettings}</h1>
          <p className="page-subtitle">
            {COPY.silences.dragTheThresholdOrPickA}</p>
        </div>
        <span className="flow-meta" data-testid="analysis-ms">
          {COPY.silences.reAnalysis}{analysisMs.toFixed(1)} {COPY.silences.msFromCachedFrames}</span>
      </header>

      {lockedSelected ? (
        <Banner kind="warning" title={COPY.silences.lockedTrackSelected}>
          {stateCopy('lockedTracks')}</Banner>
      ) : null}

      <Card title={COPY.silences.preview} help={COPY.silences.silencesAreRedTheGreenEdges}>
        <WaveformView
          durationMs={duration}
          peaks={wave?.peaks ?? []}
          remove={remove}
          margins={margins}
          thresholdDb={settings.auto ? result?.detectedDb ?? settings.thresholdDb : settings.thresholdDb}
          autoThreshold={settings.auto}
          onThresholdChange={(thresholdDb) =>
            requestAnalysis({ ...settings, auto: false, thresholdDb })
          }
          playheadMs={playhead}
          onSeek={seek}
        />
        <div className="player">
          <Button
            variant="secondary"
            aria-label={playing ? COPY.silences.pausePreview : COPY.silences.playPreview}
            onClick={() => void togglePlay()}
          >
            {playing ? (
              <Pause size={16} strokeWidth={1.75} aria-hidden="true" />
            ) : (
              <Play size={16} strokeWidth={1.75} aria-hidden="true" />
            )}
            {playing ? COPY.silences.pause : COPY.silences.play}
          </Button>
          <div className="player__speeds" role="group" aria-label={COPY.silences.playbackSpeed}>
            {SPEEDS.map((value) => (
              <button
                key={value}
                type="button"
                className={`player__speed ${speed === value ? 'is-selected' : ''}`.trim()}
                aria-pressed={speed === value}
                onClick={() => setSpeed(value)}
              >
                ×{value}
              </button>
            ))}
          </div>
          <Toggle
            label={COPY.silences.skipSilences}
            checked={skipSilences}
            onChange={setSkipSilences}
          />
          <span className="player__time">{formatDuration(playhead)} / {formatDuration(duration)}</span>
        </div>
      </Card>

      <div className="flow-summary" aria-live="polite">
        <strong>{remove.length} {COPY.silences.silence}{remove.length === 1 ? '' : 's'}</strong>
        <span>{COPY.silences.saves}{formatSaved(result?.savedMs ?? 0)} ({percent}%)</span>
        {result?.thresholdFallback ? (
          <span className="flow-warning">{COPY.silences.automaticThresholdUsedTheSafeFallback}</span>
        ) : null}
      </div>

      <div className="flow-grid">
        <Card
          title={COPY.silences.detection}
          help={COPY.silences.autoFindsTheNoiseFloorDragging}
        >
          <Toggle
            label={COPY.silences.autoThreshold}
            checked={settings.auto}
            onChange={(auto) => requestAnalysis({ ...settings, auto })}
          />
          <div className="detection-value">
            <span className="field__label">{COPY.silences.detected}</span>
            <strong>{Math.round(result?.detectedDb ?? settings.thresholdDb)} {COPY.silences.dB}</strong>
          </div>
          <Slider
            label={COPY.silences.threshold}
            value={settings.auto ? Math.round(result?.detectedDb ?? settings.thresholdDb) : settings.thresholdDb}
            min={-120}
            max={0}
            unit="dB"
            disabled={settings.auto}
            onChange={(thresholdDb) =>
              requestAnalysis({ ...settings, auto: false, thresholdDb })
            }
          />
          <div className="preset-row">
            {displayPresets.map((preset) => (
              <Chip
                key={preset.id}
                label={preset.name}
                selected={presetId === preset.id}
                title={preset.builtin ? COPY.silences.builtInPreset : COPY.silences.yourPreset}
                onClick={() => applyPreset(preset)}
              />
            ))}
            <button
              type="button"
              className="chip chip--add"
              aria-label={COPY.silences.saveCurrentTimingAsAPreset}
              title={COPY.silences.saveCurrentTimingAsAPreset}
              onClick={addCustomPreset}
            >
              <Plus size={14} strokeWidth={1.75} />
            </button>
          </div>
          <div className="flow-row">
            <input
              ref={fileInput}
              type="file"
              accept="application/json,.json"
              className="sr-only"
              aria-label={COPY.silences.importSilencePresets}
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (file) void importPresets(file);
                event.target.value = '';
              }}
            />
            <Button variant="ghost" onClick={() => fileInput.current?.click()}>
              <Upload size={16} strokeWidth={1.75} aria-hidden="true" />
              {COPY.silences.import}</Button>
            <Button variant="ghost" onClick={exportPresets}>
              <Download size={16} strokeWidth={1.75} aria-hidden="true" />
              {COPY.silences.export}</Button>
          </div>
        </Card>

        <Card title={COPY.silences.timing} help={COPY.silences.editingAnyFieldSwitchesThePreset}>
          <NumberField
            label={COPY.silences.removeSilencesLongerThan}
            value={settings.removeLongerThanMs}
            min={0}
            max={60_000}
            unit="ms"
            onValueChange={(removeLongerThanMs) => changeTiming({ removeLongerThanMs })}
          />
          <NumberField
            label={COPY.silences.keepTalksLongerThan}
            value={settings.keepTalksLongerThanMs}
            min={0}
            max={60_000}
            unit="ms"
            onValueChange={(keepTalksLongerThanMs) => changeTiming({ keepTalksLongerThanMs })}
          />
          <div className="flow-grid flow-grid--two">
            <NumberField
              label={COPY.silences.marginBefore}
              value={settings.marginBeforeMs}
              min={0}
              max={2_000}
              unit="ms"
              onValueChange={(marginBeforeMs) => changeTiming({ marginBeforeMs })}
            />
            <NumberField
              label={COPY.silences.marginAfter}
              value={settings.marginAfterMs}
              min={0}
              max={2_000}
              unit="ms"
              onValueChange={(marginAfterMs) => changeTiming({ marginAfterMs })}
            />
          </div>
          <div className="timing-mode">
            <span className="field__label">{COPY.silences.mode}</span>
            <Button variant="secondary" disabled>
              <Volume2 size={16} strokeWidth={1.75} aria-hidden="true" />
              {COPY.silences.removeV1}</Button>
          </div>
        </Card>
      </div>

      <footer className="flow-actions">
        <span className="flow-actions__hint">
          {result && !stale
            ? `${formatSaved(result.savedMs)} will be removed.`
            : COPY.silences.analysing}
        </span>
        <RangeStrip durationMs={duration} range={range} playheadMs={playhead} />
        <Button
          variant="primary"
          disabled={
            !result || stale || hostRemovals.length === 0 || qeMissing || checkingCut
          }
          loading={checkingCut}
          onClick={() => void startCut()}
        >
          <Scissors size={16} strokeWidth={1.75} aria-hidden="true" />
          {COPY.silences.cutSilences}</Button>
      </footer>

      {qeMissing ? (
        <p className="flow-warning" role="alert">
          {COPY.silences.cutDisabledNoQe}
        </p>
      ) : null}

      <RunDialog
        open={runOpen}
        request={runRequest}
        settings={settings}
        result={result}
        onClose={() => setRunOpen(false)}
        onCancelled={(restored) => {
          setRunOpen(false);
          if (!restored) notify(COPY.silences.theRunWasCancelledBeforeThe, 'info');
        }}
        onFinished={(info) => {
          setRunOpen(false);
          setFinished(info);
          setRestored(false);
        }}
        notify={notify}
      />

      <Modal
        open={guard?.kind === 'usage'}
        title={COPY.silences.usedElsewhereTitle}
        onRequestClose={() => setGuard(null)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setGuard(null)}>
              {COPY.silences.cutAnywayCancel}
            </Button>
            <Button
              variant="primary"
              loading={checkingCut}
              onClick={() => void confirmUsage()}
            >
              {COPY.silences.usedElsewhereContinue}
            </Button>
          </>
        }
      >
        {guard?.kind === 'usage' ? (
          <p>
            {(guard.usage.capped
              ? COPY.silences.usedElsewhereCappedTemplate
              : COPY.silences.usedElsewhereTemplate
            ).replace('{count}', String(guard.usage.containingCount))}
          </p>
        ) : null}
      </Modal>

      <Modal
        open={guard?.kind === 'memory'}
        title={COPY.silences.memoryWarningTitle}
        onRequestClose={() => setGuard(null)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setGuard(null)}>
              {COPY.silences.cutAnywayCancel}
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                setGuard(null);
                setRunOpen(true);
              }}
            >
              {COPY.silences.continueLabel}
            </Button>
          </>
        }
      >
        {guard?.kind === 'memory' ? <p>{memoryWarningText(guard.check)}</p> : null}
      </Modal>

      <Modal
        open={guard?.kind === 'dialog'}
        title={COPY.silences.dialogWaitingTitle}
        onRequestClose={() => setGuard(null)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setGuard(null)}>
              {COPY.silences.close}
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                setGuard(null);
                void startCut();
              }}
            >
              {COPY.silences.retry}
            </Button>
          </>
        }
      >
        <p>{COPY.silences.dialogWaitingBody}</p>
      </Modal>

      <Modal
        open={finished !== null}
        title={COPY.silences.finished}
        onRequestClose={() => setFinished(null)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setFinished(null)}>
              {COPY.silences.close}</Button>
            <Button variant="primary" onClick={() => navigate('captions-sections')}>
              {COPY.silences.nextCaptions}</Button>
          </>
        }
      >
        {finished ? (
          <div className="finish-copy">
            <p>
              {COPY.silences.finishedIn}<strong>{formatDuration(finished.elapsedMs)}</strong>{COPY.silences.savedYou}<strong>{formatSaved(finished.savedMs)}</strong>.
            </p>
            <p>{COPY.silences.backupsStayInTheHostBin}</p>
            <div className="flow-row">
              <Button
                variant="secondary"
                disabled={restored}
                onClick={async () => {
                  try {
                    const outcome = await restoreBackup(finished.backupId);
                    setRestored(true);
                    notify(restoreNotice(COPY.silences.backupRestored, outcome), 'success');
                  } catch (error) {
                    notify(`${COPY.silences.restoreFailed}${describeError(error)}`, 'error');
                  }
                }}
              >
                <RotateCcw size={16} strokeWidth={1.75} aria-hidden="true" />
                {restored ? COPY.silences.backupRestored2 : COPY.silences.restoreBackup}
              </Button>
              <Button
                variant="ghost"
                onClick={() => notify(COPY.silences.backupsLiveInTheHostBin, 'info')}
              >
                <FolderOpen size={16} strokeWidth={1.75} aria-hidden="true" />
                {COPY.silences.openBackupsBin}</Button>
            </div>
          </div>
        ) : null}
      </Modal>
    </main>
  );
}

type RunStage = 'idle' | 'analysing' | 'backing' | 'cutting' | 'verifying' | 'done';

function stageFromProgress(stage: string): RunStage | null {
  switch (stage) {
    case 'analysing':
      return 'analysing';
    case 'backing_up':
    case 'backed_up':
      return 'backing';
    case 'cutting':
      return 'cutting';
    case 'transitions':
    case 'markers':
    case 'readBackVerify':
    case 'verifying':
      return 'verifying';
    case 'done':
      return 'done';
    default:
      return null;
  }
}

function RunDialog({
  open,
  request,
  settings,
  result,
  onClose,
  onCancelled,
  onFinished,
  notify,
}: {
  open: boolean;
  request: SilenceRunRequest;
  settings: SilenceSettings;
  result: SilenceResult | null;
  onClose: () => void;
  onCancelled: (restored: boolean) => void;
  onFinished: (info: {
    savedMs: number;
    elapsedMs: number;
    backupId: string;
  }) => void;
  notify: (message: string, kind?: 'info' | 'success' | 'warning' | 'error') => void;
}) {
  const { restoreBackup } = useApp();
  const restoreRef = useRef(restoreBackup);
  restoreRef.current = restoreBackup;
  const [stage, setStage] = useState<RunStage>('idle');
  const [percent, setPercent] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [failed, setFailed] = useState<{ code?: string; message: string } | null>(null);
  const [prompt, setPrompt] = useState<MemoryPrompt | null>(null);
  const jobRef = useRef('');
  const backupRef = useRef<string | null>(null);
  const requestRef = useRef(request);
  requestRef.current = request;
  const started = useRef(0);
  const attempt = useRef(0);
  const timerRef = useRef<number | null>(null);
  const notifyRef = useRef(notify);
  notifyRef.current = notify;
  const onFinishedRef = useRef(onFinished);
  onFinishedRef.current = onFinished;
  const onCancelledRef = useRef(onCancelled);
  onCancelledRef.current = onCancelled;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const launchRef = useRef<() => void>(() => undefined);

  const stopTimer = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    started.current = 0;
  };

  const restoreWithNotice = async (backupId: string, successMessage: string) => {
    try {
      const outcome = await restoreRef.current(backupId);
      notifyRef.current(restoreNotice(successMessage, outcome), 'warning');
      return true;
    } catch (error) {
      notifyRef.current(
        `${COPY.silences.runIncompleteBackupKept} ${describeError(error)}`,
        'error',
      );
      return false;
    }
  };

  const launch = async () => {
    attempt.current += 1;
    const currentJob = `silence-${Date.now()}-${attempt.current}`;
    jobRef.current = currentJob;
    backupRef.current = null;
    setFailed(null);
    setPrompt(null);
    setStage('analysing');
    setPercent(2);
    setElapsed(0);
    stopTimer();
    started.current = performance.now();
    timerRef.current = window.setInterval(() => {
      if (started.current > 0) {
        setElapsed((performance.now() - started.current) / 1000);
      }
    }, 200);
    try {
      const report: RunReport = await bridge().silenceRun(currentJob, requestRef.current, {
        onProgress: (progress: RunProgressInfo) => {
          if (progress.jobId !== currentJob) return;
          const next = stageFromProgress(progress.stage);
          if (next) setStage(next);
          setPercent((value) => Math.max(value, Math.min(100, progress.percent)));
          if (progress.backupId) backupRef.current = progress.backupId;
        },
        onMemoryPrompt: (nextPrompt) => setPrompt(nextPrompt),
      });
      if (report.backupId) backupRef.current = report.backupId;
      stopTimer();
      if (report.status === 'completed') {
        setStage('done');
        setPercent(100);
        setElapsed(report.wallMs / 1000);
        onFinishedRef.current({
          savedMs: report.savedMs,
          elapsedMs: report.wallMs,
          backupId: report.backupId ?? '',
        });
        return;
      }
      if (report.status === 'noChanges') {
        notifyRef.current(COPY.silences.noChangesFound, 'info');
        setStage('idle');
        onCloseRef.current();
        return;
      }
      if (report.status === 'cancelled' || report.status === 'memoryStopped') {
        if (report.restoreOffered && report.backupId) {
          await restoreWithNotice(report.backupId, COPY.silences.backupRestored);
          setStage('idle');
          onCancelledRef.current(true);
        } else {
          setStage('idle');
          onCloseRef.current();
          onCancelledRef.current(false);
        }
        return;
      }
      if (report.status === 'timedOut') {
        setFailed({ code: 'host_timeout', message: COPY.silences.dialogWaitingBody });
        setStage('idle');
        return;
      }
      if (
        report.restoreOffered &&
        report.backupId &&
        report.errorCode === 'host_disconnected'
      ) {
        const restored = await restoreWithNotice(
          report.backupId,
          COPY.silences.backupRestored,
        );
        if (restored) {
          setStage('idle');
          onCancelledRef.current(true);
          return;
        }
      }
      setFailed({
        code: report.errorCode,
        message:
          report.errorCode === 'host_disconnected'
            ? stateCopy('bridgeLost')
            : report.errorCode === 'backup_failed'
              ? stateCopy('backupFailed')
              : report.errorMessage || COPY.silences.theRunStopped,
      });
      setStage('idle');
    } catch (error) {
      stopTimer();
      const code = (error as { code?: string }).code;
      if (code === 'host_timeout') {
        setFailed({ code: 'host_timeout', message: COPY.silences.dialogWaitingBody });
        setStage('idle');
        return;
      }
      if (code === 'host_disconnected' && backupRef.current) {
        const restored = await restoreWithNotice(
          backupRef.current,
          COPY.silences.backupRestored,
        );
        if (restored) {
          setStage('idle');
          onCancelledRef.current(true);
          return;
        }
      }
      setFailed({
        code,
        message:
          code === 'host_disconnected'
            ? stateCopy('bridgeLost')
            : code === 'disk_full'
              ? stateCopy('diskLow')
              : code === 'backup_failed'
                ? stateCopy('backupFailed')
                : describeError(error),
      });
      setStage('idle');
    }
  };
  launchRef.current = () => void launch();

  useEffect(() => {
    if (failed?.code !== 'host_disconnected' || !backupRef.current) return;
    let alive = true;
    const timer = window.setInterval(() => {
      if (!alive || !backupRef.current) return;
      void restoreRef
        .current(backupRef.current)
        .then((outcome) => {
          if (!alive) return;
          window.clearInterval(timer);
          notifyRef.current(
            restoreNotice(COPY.silences.backupRestored, outcome),
            'warning',
          );
          setFailed(null);
          onCancelledRef.current(true);
        })
        .catch(() => undefined);
    }, 2000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [failed?.code]);

  useEffect(() => {
    if (!open) {
      stopTimer();
      setStage('idle');
      setPercent(0);
      setElapsed(0);
      setFailed(null);
      setPrompt(null);
      backupRef.current = null;
      return;
    }
    launchRef.current();
    return () => stopTimer();
  }, [open]);

  const retry = async () => {
    if (backupRef.current) {
      const restored = await restoreWithNotice(
        backupRef.current,
        COPY.silences.cancelledDuringCuttingTheBackupWas,
      );
      if (!restored) return;
    }
    setFailed(null);
    launchRef.current();
  };

  const cancel = async () => {
    if (failed) {
      if (backupRef.current) {
        const restored = await restoreWithNotice(
          backupRef.current,
          COPY.silences.theCutFailedTheBackupWas,
        );
        if (!restored) return;
      }
      onCloseRef.current();
      onCancelledRef.current(true);
      return;
    }
    if (stage === 'done') {
      onCloseRef.current();
      return;
    }
    try {
      await bridge().cancelSilenceRun(jobRef.current);
    } catch (error) {
      notifyRef.current(`${COPY.silences.runStoppedWithError}: ${describeError(error)}`, 'error');
    }
  };

  const restoreFailed = async () => {
    if (!backupRef.current) return;
    const restored = await restoreWithNotice(
      backupRef.current,
      COPY.silences.theCutFailedTheBackupWas,
    );
    if (!restored) return;
    setFailed(null);
    setStage('idle');
    setPrompt(null);
    onCancelledRef.current(true);
  };

  const closeFailed = () => {
    setFailed(null);
    onCloseRef.current();
  };

  const answerPrompt = async (choice: 'continue' | 'stopAndRestore') => {
    setPrompt(null);
    try {
      await bridge().silenceMemoryChoice(jobRef.current, choice);
    } catch (error) {
      notifyRef.current(describeError(error), 'error');
    }
  };

  const labels: Record<RunStage, string> = {
    idle: COPY.silences.stageStarting,
    analysing: COPY.silences.stageAnalysing,
    backing: COPY.silences.stageBackingUp,
    cutting: COPY.silences.stageCutting,
    verifying: COPY.silences.stageVerifying,
    done: COPY.silences.stageDone,
  };
  const order: RunStage[] = ['analysing', 'backing', 'cutting', 'verifying', 'done'];
  const promptText = prompt
    ? COPY.silences.memoryPromptRest.replace('{free}', String(Math.round(prompt.sample.availableMb)))
    : '';
  const failedAction = failed ? (
    <>
      {backupRef.current ? (
        <Button variant="secondary" onClick={() => void restoreFailed()}>
          {COPY.silences.restoreBackup}
        </Button>
      ) : null}
      {failed.code === 'host_timeout' ? (
        <Button variant="secondary" onClick={() => void retry()}>
          {COPY.silences.retry}
        </Button>
      ) : null}
    </>
  ) : undefined;
  return (
    <Modal
      open={open}
      title={failed?.code === 'host_timeout' ? COPY.silences.dialogWaitingTitle : COPY.silences.cuttingSilences}
      onRequestClose={() => void (failed ? closeFailed() : cancel())}
      footer={
        stage !== 'done' ? (
          <Button
            variant="secondary"
            onClick={() => void (failed ? closeFailed() : cancel())}
          >
            {failed ? COPY.silences.close : COPY.silences.cancel}
          </Button>
        ) : null
      }
    >
      <div className="run-stages">
        {order.map((key, index) => {
          const state =
            order.indexOf(stage) > index ? 'done' : stage === key ? 'current' : 'future';
          return (
            <span key={key} className={`run-stage run-stage--${state}`.trim()}>
              {labels[key]}
            </span>
          );
        })}
      </div>
      <Progress label={labels[stage]} value={percent} />
      <p className="flow-meta">
        {settings.removeLongerThanMs} {COPY.silences.msMinimumSilence}{' '}
        {result?.remove.length ?? 0} {COPY.silences.cuts}
        {elapsed.toFixed(1)} {COPY.silences.secondsElapsedRestores}
      </p>
      {prompt ? (
        <Banner
          kind="warning"
          title={COPY.silences.lowMemoryTitle}
          action={
            <>
              <Button variant="secondary" onClick={() => void answerPrompt('continue')}>
                {COPY.silences.continueRun}
              </Button>
              <Button variant="ghost" onClick={() => void answerPrompt('stopAndRestore')}>
                {COPY.silences.stopAndRestore}
              </Button>
            </>
          }
        >
          {promptText}
        </Banner>
      ) : null}
      {failed ? (
        <Banner kind="error" title={COPY.silences.theRunStopped} action={failedAction}>
          {failed.message}
        </Banner>
      ) : null}
    </Modal>
  );
}
