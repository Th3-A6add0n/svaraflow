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
import { describeError, isPackError } from '../errors';
import { formatDuration, formatSaved, percentSaved } from '../format';
import { readTextFile } from '../file';
import { COPY, hostDifference, stateCopy } from '../strings';
import {
  absoluteRemovals,
  advancePlayhead,
  marginBands,
  mergeAnalyses,
} from '../timeline';
import type {
  ClipSpec,
  Preset,
  PresetDocuments,
  Range,
  RunRecord,
  ScopeMode,
  SilenceResult,
  SilenceSettings,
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
  keepTalksLongerThanMs: 100,
  marginBeforeMs: 60,
  marginAfterMs: 80,
};

function defaultSettings(timing: SilenceTiming = DEFAULT_TIMING): SilenceSettings {
  return {
    thresholdDb: -40,
    auto: true,
    ...timing,
    mode: 'remove',
  };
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
    setSilenceSelection,
  } = useApp();
  const [scope, setScope] = useState<ScopeMode | null>(null);
  const [trackIds, setTrackIds] = useState<string[]>(
    sequence?.tracks.map((track) => track.id) ?? [],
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

  useEffect(() => {
    if (sequence) {
      setTrackIds((current) =>
        current.length > 0 ? current : sequence.tracks.map((track) => track.id),
      );
    }
  }, [sequence]);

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
        setTrackIds(selection.trackIds);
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

  const selectedTracks = (sequence?.tracks ?? []).filter((track) =>
    trackIds.includes(track.id),
  );
  const locked = selectedTracks.some((track) => track.locked);
  const noTracks = sequence !== null && sequence.tracks.length === 0;
  const selectedAvailable = (available?.trackIds ?? []).filter((id) =>
    trackIds.includes(id),
  );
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
      ranges: available.ranges,
    });
    navigate('silences-settings');
  };

  const restore = async (run: RunRecord) => {
    setRestoring(run.id);
    try {
      await bridge().restore(run.backupId);
      setRuns(await bridge().runHistory());
      notify(`Restored ${run.sequenceName}.`, 'success');
    } catch (error) {
      notify(`Restore failed: ${describeError(error)}`, 'error');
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
          <span><i className="legend-swatch legend-swatch--ignored" /> {COPY.silences.ignored}</span>
          <span><i className="legend-swatch legend-swatch--affected" /> {COPY.silences.affected}</span>
        </div>
        <div className="track-list">
          {(sequence?.tracks ?? []).map((track, index) => (
            <TrackRow
              key={track.id}
              name={track.name}
              checked={trackIds.includes(track.id)}
              locked={track.locked}
              seed={index + 1}
              affected={trackIds.includes(track.id) && !track.locked}
              onCheckedChange={(checked) =>
                setTrackIds((current) =>
                  checked
                    ? [...current, track.id]
                    : current.filter((id) => id !== track.id),
                )
              }
            />
          ))}
          {(sequence?.tracks.length ?? 0) === 0 ? (
            <p className="flow-meta">{COPY.silences.noAudioTracksWereReturnedBy}</p>
          ) : null}
        </div>
        <div className="flow-row">
          <Button
            variant="ghost"
            onClick={() => setTrackIds([])}
            disabled={trackIds.length === 0}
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
    silenceSelection,
    navigate,
    notify,
  } = useApp();
  const selection = silenceSelection ?? {
    scope: 'entire' as ScopeMode,
    trackIds: sequence?.tracks.map((track) => track.id) ?? [],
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
  const lockedSelected = (sequence?.tracks ?? []).some(
    (track) => selection.trackIds.includes(track.id) && track.locked,
  );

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
          disabled={!result || stale || hostRemovals.length === 0}
          onClick={() => setRunOpen(true)}
        >
          <Scissors size={16} strokeWidth={1.75} aria-hidden="true" />
          {COPY.silences.cutSilences}</Button>
      </footer>

      <RunDialog
        open={runOpen}
        settings={settings}
        result={result}
        removals={hostRemovals}
        onClose={() => setRunOpen(false)}
        onCancelled={() => {
          setRunOpen(false);
          notify(COPY.silences.theRunWasCancelledBeforeThe, 'info');
        }}
        onFinished={(info) => {
          setRunOpen(false);
          setFinished(info);
          setRestored(false);
        }}
        onOpenPacks={() => navigate('packs')}
        notify={notify}
      />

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
                  await bridge().restore(finished.backupId);
                  setRestored(true);
                  notify(COPY.silences.backupRestored, 'success');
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

function RunDialog({
  open,
  settings,
  result,
  removals,
  onClose,
  onCancelled,
  onFinished,
  onOpenPacks,
  notify,
}: {
  open: boolean;
  settings: SilenceSettings;
  result: SilenceResult | null;
  removals: Range[];
  onClose: () => void;
  onCancelled: () => void;
  onFinished: (info: { savedMs: number; elapsedMs: number; backupId: string }) => void;
  onOpenPacks: () => void;
  notify: (message: string, kind?: 'info' | 'success' | 'warning' | 'error') => void;
}) {
  const [stage, setStage] = useState<'idle' | 'analysing' | 'backing' | 'cutting' | 'done'>('idle');
  const [percent, setPercent] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [failed, setFailed] = useState<string | null>(null);
  const [failedCode, setFailedCode] = useState<string | undefined>();
  const backupRef = useRef<string | null>(null);
  const cancelled = useRef(false);
  const restored = useRef(false);
  const started = useRef(0);
  const onFinishedRef = useRef(onFinished);
  onFinishedRef.current = onFinished;
  const resultRef = useRef(result);
  resultRef.current = result;

  useEffect(() => {
    if (!open) {
      setStage('idle');
      setPercent(0);
      backupRef.current = null;
      return;
    }
    cancelled.current = false;
    restored.current = false;
    setFailed(null);
    setElapsed(0);
    started.current = performance.now();
    void (async () => {
      try {
        setStage('analysing');
        setPercent(8);
        setElapsed(0);
        await new Promise((resolve) => setTimeout(resolve, 300));
        if (cancelled.current) return;
        setStage('backing');
        setPercent(30);
        setElapsed(0.3);
        const backup = await bridge().backupCreate();
        backupRef.current = backup;
        await new Promise((resolve) => setTimeout(resolve, 250));
        if (cancelled.current) return;
        setStage('cutting');
        setPercent(55);
        setElapsed(0.55);
        const ranges = removals;
        await new Promise((resolve) => setTimeout(resolve, 350));
        if (cancelled.current) return;
        const report = await bridge().cutApply(backup, ranges);
        if (report.applied !== ranges.length) {
          throw Object.assign(
            new Error(
              `The host applied ${report.applied} of ${ranges.length} cuts.`,
            ),
            { code: 'partial_apply' },
          );
        }
        if (cancelled.current) {
          if (!restored.current) {
            restored.current = true;
            await bridge().restore(backup);
          }
          return;
        }
        setPercent(100);
        setElapsed(Number(((performance.now() - started.current) / 1000).toFixed(1)));
        setStage('done');
        onFinishedRef.current({
          savedMs: resultRef.current?.savedMs ?? 0,
          elapsedMs: performance.now() - started.current,
          backupId: backup,
        });
      } catch (error) {
        if (backupRef.current && !restored.current) {
          restored.current = true;
          try {
            await bridge().restore(backupRef.current);
            notify(COPY.silences.theCutFailedTheBackupWas, 'warning');
          } catch {
            notify(COPY.silences.theCutFailedAndTheBackup, 'error');
          }
        }
        const code = (error as { code?: string }).code;
        setFailedCode(code);
        setFailed(
          isPackError(code)
            ? stateCopy('modelMissing')
            : code === 'host_disconnected'
              ? stateCopy('bridgeLost')
              : code === 'disk_full'
                ? stateCopy('diskLow')
                : code === 'backup_failed'
                  ? stateCopy('backupFailed')
                  : describeError(error),
        );
        setStage('idle');
      }
    })();
  }, [open]);

  const cancel = async () => {
    cancelled.current = true;
    const backup = backupRef.current;
    if (stage === 'cutting' && backup && !restored.current) {
      restored.current = true;
      await bridge().restore(backup);
      notify(COPY.silences.cancelledDuringCuttingTheBackupWas, 'warning');
    } else {
      onCancelled();
    }
    onClose();
  };

  const labels = {
    idle: 'Starting',
    analysing: 'Analysing',
    backing: 'Backing up',
    cutting: 'Cutting',
    done: 'Done',
  };

  return (
    <Modal
      open={open}
      title={COPY.silences.cuttingSilences}
      onRequestClose={() => void cancel()}
      footer={
        stage !== 'done' ? (
          <Button variant="secondary" onClick={() => void cancel()}>
            {COPY.silences.cancel}</Button>
        ) : null
      }
    >
      <div className="run-stages">
        {(['analysing', 'backing', 'cutting', 'done'] as const).map((key, index) => {
          const order = ['analysing', 'backing', 'cutting', 'done'];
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
        {result?.remove.length ?? 0} {COPY.silences.cuts}{elapsed.toFixed(1)} {COPY.silences.sElapsedCancelDuringCuttingRestores}</p>
      {failed ? (
        <Banner
          kind="error"
          title={COPY.silences.theRunStopped}
          action={
            failedCode === 'host_disconnected' && backupRef.current ? (
              <Button
                variant="secondary"
                onClick={async () => {
                  const backup = backupRef.current;
                  if (!backup) return;
                  try {
                    await bridge().restore(backup);
                    setFailed(null);
                    setFailedCode(undefined);
                    notify(COPY.silences.backupRestored, 'success');
                  } catch (error) {
                    notify(`Restore failed: ${describeError(error)}`, 'error');
                  }
                }}
              >
                {COPY.silences.restoreBackup}</Button>
            ) : isPackError(failedCode) ? (
              <Button variant="secondary" onClick={onOpenPacks}>
                {COPY.silences.openPacks}</Button>
            ) : undefined
          }
        >
          {failed}
        </Banner>
      ) : null}
    </Modal>
  );
}
