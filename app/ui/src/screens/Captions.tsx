import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowRight,
  Captions as CaptionsIcon,
  CheckCircle2,
  DownloadCloud,
  FileText,
  Trash2,
  Upload,
} from 'lucide-react';

import { useApp } from '../app-context';
import { bridge, defaultStyle } from '../bridge';
import { describeError } from '../errors';
import { readTextFile } from '../file';
import { formatDuration } from '../format';
import { guardRetryCount, resolvedLanguage } from '../timeline';
import { hostDifference, stateCopy } from '../strings';
import type {
  CaptionStyle,
  Chunk,
  FlowSettings,
  InstalledPack,
  Preset,
  PresetDocuments,
  Range,
  ScopeMode,
  Transcript,
} from '../types';
import type { TranscribeOutcome } from '../bridge';
import {
  Banner,
  Button,
  Card,
  Modal,
  NumberField,
  Progress,
  SearchableList,
  SegmentedControl,
  Toggle,
  TrackRow,
} from '../ui';
import { CaptionPreview } from '../components/CaptionPreview';
import { PositionSize, StyleEditor } from '../components/StyleEditor';
import { TranscriptEditor } from '../components/TranscriptEditor';

const LANGUAGES = [
  ['hinglish', 'Hinglish (Roman)', 'Hinglish', '874 MB'],
  ['hi', 'Hindi (Devanagari)', 'Indic', '610 MB'],
  ['en', 'English', 'Global', '874 MB'],
  ['es', 'Spanish', 'Global', '874 MB'],
  ['ja', 'Japanese', 'Global', '874 MB'],
  ['fr', 'French', 'Global', '874 MB'],
  ['it', 'Italian', 'Global', '874 MB'],
  ['de', 'German', 'Global', '874 MB'],
  ['zh', 'Chinese', 'Global', '874 MB'],
  ['te', 'Telugu', 'Indic', '610 MB'],
  ['ta', 'Tamil', 'Indic', '610 MB'],
  ['ml', 'Malayalam', 'Indic', '610 MB'],
  ['kn', 'Kannada', 'Indic', '610 MB'],
  ['bn', 'Bengali', 'Indic', '610 MB'],
  ['vi', 'Vietnamese', 'Global', '874 MB'],
  ['th', 'Thai', 'Global', '874 MB'],
  ['mr', 'Marathi', 'Indic', '610 MB'],
  ['ur', 'Urdu', 'Indic', '610 MB'],
  ['ar', 'Arabic', 'Global', '874 MB'],
  ['ru', 'Russian', 'Global', '874 MB'],
  ['pt', 'Portuguese', 'Global', '874 MB'],
  ['ko', 'Korean', 'Global', '874 MB'],
] as const;

const PACK_FOR_LANGUAGE: Record<string, string> = {
  hinglish: 'hinglish',
  hi: 'indic',
  te: 'indic',
  ta: 'indic',
  ml: 'indic',
  kn: 'indic',
  bn: 'indic',
  mr: 'indic',
  ur: 'indic',
};

function charsFor(width = 1920, height = 1080): number {
  if (height > width) return 22;
  if (height === width) return 28;
  return 40;
}

function flowDefaults(width = 1920, height = 1080): FlowSettings {
  return {
    style: 'follow_speech',
    charsPerLine: charsFor(width, height),
    lines: 2,
    lineGapPct: 12,
    minGapBetweenCaptionsMs: 80,
    maxWordsPerCaption: 5,
    maxDurationMs: 3500,
    pauseMs: 200,
    maxCps: 20,
    minDurationMs: 300,
  };
}

export function Captions({ step }: { step: 'sections' | 'language' | 'transcribing' | 'settings' }) {
  switch (step) {
    case 'sections':
      return <CaptionsSections />;
    case 'language':
      return <CaptionsLanguage />;
    case 'transcribing':
      return <CaptionsTranscribing />;
    case 'settings':
      return <CaptionsSettings />;
  }
}

function CaptionsSections() {
  const {
    sequence,
    hosts,
    hostConnection,
    refreshHosts,
    navigate,
    setCaptionDraft,
    notify,
  } = useApp();
  const [scope, setScope] = useState<ScopeMode | null>(null);
  const [trackIds, setTrackIds] = useState<string[]>(
    sequence?.tracks.map((track) => track.id) ?? [],
  );
  const [selected, setSelected] = useState<{
    ranges: Range[];
    trackIds: string[];
  } | null>(null);
  const [checking, setChecking] = useState(false);
  const canValidate = scope !== null && selected !== null && trackIds.length > 0;
  const locked = (sequence?.tracks ?? []).some(
    (track) => trackIds.includes(track.id) && track.locked,
  );

  useEffect(() => {
    setSelected(null);
    if (!scope) return;
    let alive = true;
    setChecking(true);
    void (async () => {
      try {
        const selection = await bridge().scopeGet(scope);
        if (!alive) return;
        if (selection.ranges.length === 0) {
          notify('The host returned no selected range.', 'warning');
          return;
        }
        if (selection.trackIds.length === 0) {
          notify('The host returned no audio tracks for this scope.', 'warning');
          return;
        }
        setSelected({ ranges: selection.ranges, trackIds: selection.trackIds });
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

  const selectedDuration = selected
    ? selected.ranges.reduce(
        (total, range) => total + (range.endMs - range.startMs),
        0,
      )
    : 0;

  const validate = async () => {
    if (!scope || !selected) return;
    try {
      const map = await bridge().audioMap(selected.trackIds);
      if (map.clips.length === 0) {
        notify('The host returned no audio for the selected tracks.', 'error');
        return;
      }
      const range = {
        startMs: selected.ranges[0].startMs,
        endMs: selected.ranges[selected.ranges.length - 1].endMs,
      };
      setCaptionDraft({
        transcript: null,
        language: '',
        packId: '',
        sequenceId: sequence?.id ?? 'default',
        sequenceName: sequence?.name ?? 'Sequence',
        audioPath: map.clips.find((clip) => clip.enabled)?.path ?? '',
        clips: map.clips,
        range,
      });
      navigate('captions-language');
    } catch (error) {
      notify(`Cannot read the selected audio: ${describeError(error)}`, 'error');
    }
  };

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">Captions · Sections</h1>
          <p className="page-subtitle">
            Captions are built from the audio in the chosen range, then placed
            on a nested sequence without renaming the original.
          </p>
        </div>
      </header>
      {hosts.length === 0 ? (
        <Banner kind="warning" title="No host connected">
          Open Premiere Pro or DaVinci Resolve and load a sequence first.
        </Banner>
      ) : null}
      {!sequence ? (
        <Banner
          kind="warning"
          title="No sequence open"
          action={
            <Button variant="secondary" onClick={() => void refreshHosts()}>
              Re-check
            </Button>
          }
        >
          {stateCopy('noSequence')}
        </Banner>
      ) : (
        <p className="flow-meta">{hostDifference(hostConnection.host?.id)}</p>
      )}
      <Card title="Scope" help="Selected clips becomes available after the range is validated.">
        <SegmentedControl<ScopeMode>
          label="Scope"
          value={scope}
          options={[
            { value: 'entire', label: 'Entire timeline' },
            { value: 'inout', label: 'In/Out points' },
          ]}
          onChange={setScope}
        />
        <p className="flow-meta">
          {scope === null
            ? 'Choose the entire timeline or the in/out range.'
            : checking
              ? 'Checking the host selection…'
              : selected
                ? `${formatDuration(selectedDuration)} selected${
                    selected.ranges.length > 1
                      ? ` in ${selected.ranges.length} ranges`
                      : ''
                  }`
                : 'No range or audio was found for this scope.'}
        </p>
        <div className="track-list">
          {(sequence?.tracks ?? []).map((track, index) => (
            <TrackRow
              key={track.id}
              name={track.name}
              checked={trackIds.includes(track.id)}
              locked={track.locked}
              seed={index + 3}
              onCheckedChange={(checked) =>
                setTrackIds((current) =>
                  checked ? [...current, track.id] : current.filter((id) => id !== track.id),
                )
              }
            />
          ))}
        </div>
        {locked ? (
          <span className="flow-warning">A selected track is locked. The run is still allowed.</span>
        ) : null}
      </Card>
      <footer className="flow-actions">
        <span className={`flow-actions__hint ${canValidate ? '' : 'is-warning'}`}>
          {canValidate ? 'Ready to choose the language.' : 'Please define audio sections'}
        </span>
        <span />
        <Button variant="primary" disabled={!canValidate} onClick={validate}>
          Validate sections
        </Button>
      </footer>
    </main>
  );
}

function CaptionsLanguage() {
  const {
    captionDraft,
    setCaptionDraft,
    navigate,
    notify,
    sequence,
  } = useApp();
  const [mode, setMode] = useState<'auto' | 'pick'>('auto');
  const [language, setLanguage] = useState(captionDraft?.language ?? '');
  const [questionAnswered, setQuestionAnswered] = useState(false);
  const [transcripts, setTranscripts] = useState<Transcript[]>([]);
  const [showAll, setShowAll] = useState(false);
  const [imported, setImported] = useState<Transcript | null>(
    captionDraft?.transcript ?? null,
  );
  const [packs, setPacks] = useState<InstalledPack[]>([]);
  const [gpuBuilt, setGpuBuilt] = useState<boolean | null>(null);
  const sequenceId = captionDraft?.sequenceId ?? sequence?.id ?? 'default';

  const loadTranscripts = async () => {
    const list = await bridge().listTranscripts(sequenceId);
    setTranscripts(list.transcripts);
    if (list.unreadable) {
      notify('The transcript folder could not be read.', 'error');
    } else if (list.skipped > 0) {
      notify(`${list.skipped} transcript file(s) were skipped as unreadable.`, 'warning');
    }
  };

  useEffect(() => {
    void loadTranscripts();
    void bridge().installedPacks().then(setPacks);
    void bridge().appInfo().then((info) => setGpuBuilt(info.gpuBuilt));
    // The sequence id is the only input; the bridge is stable.
  }, [sequenceId]);

  const languageInfo = LANGUAGES.find(([value]) => value === language);
  const pickPackId = PACK_FOR_LANGUAGE[language] ?? 'global';
  const effectivePack = mode === 'auto' ? 'global' : pickPackId;
  const globalInstalled = packs.find((pack) => pack.id === 'global')?.state === 'installed';
  const sileroInstalled = packs.find((pack) => pack.id === 'silero-v6')?.state === 'installed';
  const packInstalled = packs.find((pack) => pack.id === effectivePack)?.state === 'installed';
  const canStart = imported
    ? true
    : mode === 'auto'
      ? globalInstalled && sileroInstalled
      : Boolean(language) && questionAnswered && packInstalled && sileroInstalled;

  const importSrt = async (file: File) => {
    try {
      const text = await readTextFile(file);
      const transcript = await bridge().importSrt(
        text,
        file.name,
        language || 'unknown',
        sequenceId,
      );
      setImported(transcript);
      await loadTranscripts();
      notify(`Imported ${file.name}. Word timings are estimated.`, 'success');
    } catch (error) {
      notify(`SRT import failed: ${describeError(error)}`, 'error');
    }
  };

  const start = () => {
    if (!canStart) return;
    const chosenLanguage = imported
      ? language || 'unknown'
      : mode === 'auto'
        ? 'auto'
        : language;
    const chosenPack = imported || mode === 'pick' ? pickPackId : 'global';
    setCaptionDraft({
      ...(captionDraft ?? {
        transcript: null,
        language: '',
        packId: '',
        sequenceId,
        sequenceName: sequence?.name ?? 'Sequence',
        audioPath: '',
      }),
      transcript: imported,
      language: chosenLanguage,
      packId: chosenPack,
    });
    navigate(imported ? 'captions-settings' : 'captions-transcribing');
  };

  const exportTranscript = async (transcript: Transcript) => {
    const text = await bridge().exportSrt(transcript);
    const blob = new Blob([text], { type: 'text/plain' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a');
    anchor.href = url;
    anchor.download = `${transcript.name}.srt`;
    anchor.click();
    URL.revokeObjectURL(url);
  };

  const rename = async (transcript: Transcript) => {
    const name = window.prompt('Rename transcript', transcript.name);
    if (!name || name === transcript.name) return;
    await bridge().renameTranscript(sequenceId, transcript.id, name);
    await loadTranscripts();
  };

  const remove = async (transcript: Transcript) => {
    if (!window.confirm(`Delete the transcript "${transcript.name}"?`)) return;
    await bridge().deleteTranscript(sequenceId, transcript.id);
    await loadTranscripts();
  };

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">Captions · Language</h1>
          <p className="page-subtitle">
            Hinglish and Hindi are separate entries. Auto detection can confuse
            mixed Hindi, Urdu and English, so it asks after detection when the
            result is ambiguous.
          </p>
        </div>
      </header>

      <Card title="Language" help="Auto asks before decoding when the mixture is ambiguous; Pick shows all 22 v1 entries.">
        <SegmentedControl<'auto' | 'pick'>
          label="Language mode"
          value={mode}
          options={[
            { value: 'auto', label: 'Auto language' },
            { value: 'pick', label: 'Pick language' },
          ]}
          onChange={(next) => {
            setMode(next);
            setQuestionAnswered(false);
          }}
        />
        {mode === 'auto' ? (
          <div className="question-card">
            <p>
              Detection runs first on the Global pack. If the result is Hindi,
              Urdu or English-mixed, the app asks which language you want before
              finishing the run.
            </p>
          </div>
        ) : (
          <SearchableList
            label="Search languages"
            value={language || null}
            placeholder="Search 22 languages"
            options={LANGUAGES.map(([value, label, pack, size]) => ({
              value,
              label,
              description: `${pack} pack · ${size}`,
            }))}
            onChange={(value) => {
              setLanguage(value);
              setQuestionAnswered(true);
            }}
          />
        )}
        {mode === 'pick' && languageInfo ? (
          <p className="flow-meta">
            {languageInfo[1]} uses the {languageInfo[2]} pack ({languageInfo[3]}).
            {packInstalled ? ' Installed.' : ' Download it first.'}
          </p>
        ) : null}
        {(mode === 'auto' ? !globalInstalled : !packInstalled) ? (
          <Banner
            kind="warning"
            title="Pack missing"
            action={
              <Button variant="secondary" onClick={() => navigate('packs')}>
                <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                Download ({mode === 'auto' ? '834 MB' : languageInfo?.[3]})
              </Button>
            }
          >
            The {mode === 'auto' ? 'Global' : languageInfo?.[2]} pack is not
            installed. Download it instead of starting the run.
          </Banner>
        ) : null}
        {!sileroInstalled ? (
          <Banner
            kind="warning"
            title="Speech detector missing"
            action={
              <Button variant="secondary" onClick={() => navigate('packs')}>
                Download (2.1 MB)
              </Button>
            }
          >
            The Silero v6 speech detector is required before any transcription.
          </Banner>
        ) : null}
        {gpuBuilt === false ? (
          <Banner kind="info" title="CPU only">
            This build has no GPU backend. On the CPU, 10 minutes of Hinglish
            takes about 3 minutes; Global auto-detect takes about 17 minutes.
          </Banner>
        ) : null}
      </Card>

      <Card
        title="Import SRT"
        help="Imported words are timed approximately and tagged Unknown."
      >
        <label
          className="drop-zone"
          onDragOver={(event) => event.preventDefault()}
          onDrop={(event) => {
            event.preventDefault();
            const file = event.dataTransfer.files[0];
            if (file) void importSrt(file);
          }}
        >
          <Upload size={20} strokeWidth={1.75} aria-hidden="true" />
          <span>Drop an SRT file here or choose one</span>
          <input
            type="file"
            accept=".srt,text/plain"
            className="sr-only"
            aria-label="Import SRT"
            onChange={(event) => {
              const file = event.target.files?.[0];
              if (file) void importSrt(file);
              event.target.value = '';
            }}
          />
        </label>
        {imported ? (
          <p className="flow-meta">
            <FileText size={14} strokeWidth={1.75} aria-hidden="true" /> {imported.name} ·{' '}
            {imported.chunks.length} chunks · Unknown
          </p>
        ) : null}
      </Card>

      <Card title="Previous transcriptions">
        {transcripts.length === 0 ? (
          <p className="flow-meta">No previous transcriptions yet.</p>
        ) : (
          <ul className="run-list">
            {transcripts.slice(0, showAll ? transcripts.length : 3).map((transcript) => (
              <li key={transcript.id} className="run-list__item">
                <div>
                  <strong>{transcript.name}</strong>
                  <span className="flow-meta">
                    {new Date(transcript.createdAt).toLocaleString()} ·{' '}
                    {transcript.chunks.length} chunks
                  </span>
                </div>
                <div className="flow-row">
                  <Button variant="ghost" onClick={() => void exportTranscript(transcript)}>
                    Export
                  </Button>
                  <Button variant="ghost" onClick={() => void rename(transcript)}>
                    Rename
                  </Button>
                  <Button variant="ghost" onClick={() => void remove(transcript)}>
                    <Trash2 size={14} strokeWidth={1.75} aria-hidden="true" />
                    Delete
                  </Button>
                  <Button
                    variant="secondary"
                    onClick={() => {
                      void (async () => {
                        try {
                          const fresh = await bridge().openTranscript(sequenceId, transcript.id);
                          setImported(fresh);
                          setLanguage(fresh.language);
                        } catch (error) {
                          notify(`Could not open the transcript: ${describeError(error)}`, 'error');
                        }
                      })();
                    }}
                  >
                    Choose
                  </Button>
                </div>
              </li>
            ))}
          </ul>
        )}
        {transcripts.length > 3 ? (
          <Button variant="ghost" onClick={() => setShowAll((value) => !value)}>
            {showAll ? 'Show less' : 'Show more'}
          </Button>
        ) : null}
      </Card>

      <footer className="flow-actions">
        <span className="flow-actions__hint">
          {canStart
            ? 'Ready to transcribe.'
            : imported
              ? 'Choose a language for the imported transcript.'
              : mode === 'auto'
                ? 'Download the Global pack and the speech detector first.'
                : 'Choose a language and install its packs first.'}
        </span>
        <span />
        <Button variant="primary" disabled={!canStart} onClick={start}>
          {imported ? 'Open editor' : 'Transcribe'}
          <ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
        </Button>
      </footer>
    </main>
  );
}

function CaptionsTranscribing() {
  const { captionDraft, navigate, setCaptionDraft, notify } = useApp();
  const [progress, setProgress] = useState(0);
  const [stage, setStage] = useState('Starting');
  const [eta, setEta] = useState<number | undefined>();
  const [done, setDone] = useState(false);
  const [backend, setBackend] = useState<'detecting' | 'cpu' | 'gpu'>('detecting');
  const [question, setQuestion] = useState(false);
  const [pending, setPending] = useState<TranscribeOutcome | null>(null);
  const cancelled = useRef(false);
  const started = useRef('');
  const jobId = useRef('');
  if (!jobId.current) {
    jobId.current =
      typeof crypto !== 'undefined' && 'randomUUID' in crypto
        ? crypto.randomUUID()
        : `job-${Date.now()}`;
  }
  const sequenceId = captionDraft?.sequenceId ?? 'default';

  useEffect(() => {
    if (!captionDraft?.language) return;
    const signature = `${captionDraft.language}|${captionDraft.packId}|${captionDraft.audioPath ?? ''}`;
    if (signature === started.current) return;
    started.current = signature;
    cancelled.current = false;
    void (async () => {
      try {
        const outcome = await bridge().transcribe(
          {
            audioPath: captionDraft.audioPath ?? '',
            clips: captionDraft.clips ?? [],
            range: captionDraft.range,
            language: captionDraft.language,
            packId: captionDraft.packId,
            sequenceId,
            sequenceName: captionDraft.sequenceName ?? 'Sequence',
            jobId: jobId.current,
            createdAt: new Date().toISOString(),
          },
          {
            onProgress: (event) => {
              if (cancelled.current) return;
              setProgress(event.percent);
              setStage(event.message ?? event.stage);
              setEta(event.etaMs);
              if (event.backend === 'cpu' || event.backend === 'gpu') {
                setBackend(event.backend);
              }
            },
          },
        );
        if (cancelled.current) return;
        setBackend(outcome.backend);
        if (outcome.languageQuestion) {
          setPending(outcome);
          setQuestion(true);
          return;
        }
        const retriedWindows = guardRetryCount(outcome.transcript.guardEvents);
        const retryCopy =
          retriedWindows > 0
            ? `Guard re-decoded ${retriedWindows} window${retriedWindows === 1 ? '' : 's'}.`
            : 'Transcription finished without guard retries.';
        const uncertainCopy =
          outcome.uncertainWindows > 0
            ? ` ${outcome.uncertainWindows} window${outcome.uncertainWindows === 1 ? '' : 's'} stayed uncertain.`
            : '';
        setDone(true);
        setCaptionDraft({
          ...captionDraft,
          transcript: outcome.transcript,
          language: resolvedLanguage(captionDraft.language, outcome.transcript.language),
          backend: outcome.backend,
          gpuFallback: outcome.gpuFallback,
          detectedLanguage: outcome.detectedLanguage,
          languageQuestion: false,
          uncertainWindows: outcome.uncertainWindows,
        });
        notify(
          `${retryCopy}${uncertainCopy}`,
          outcome.uncertainWindows > 0 ? 'warning' : 'success',
        );
        navigate('captions-settings');
      } catch (error) {
        if (cancelled.current) return;
        if ((error as { code?: string }).code === 'transcribe_cancelled') {
          notify('Transcription cancelled.', 'info');
          navigate('captions-language');
          return;
        }
        notify(`Transcription failed: ${describeError(error)}`, 'error');
      }
    })();
  }, [captionDraft, navigate, notify, setCaptionDraft, sequenceId]);

  const answerLanguage = async (language: string, packId: string) => {
    if (language === 'hi' || language === 'ur') {
      try {
        const packs = await bridge().listPacks();
        const indic = packs.find(
          (pack) => pack.kind === 'speech' && pack.languages.includes('hi'),
        );
        if (!indic) {
          notify(
            'Hindi and Urdu need the Indic pack (about 300 MB, planned for T6). The Packs screen lists what is available.',
            'warning',
          );
          navigate('packs');
          return;
        }
      } catch (error) {
        notify(`Cannot check the pack catalog: ${describeError(error)}`, 'error');
        return;
      }
    }
    setQuestion(false);
    setPending(null);
    setCaptionDraft({
      ...(captionDraft ?? {
        transcript: null,
        language: '',
        packId: '',
        sequenceId,
        sequenceName: 'Sequence',
        audioPath: '',
      }),
      transcript: null,
      language,
      packId,
      languageQuestion: false,
    });
  };

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">Captions · Transcribing</h1>
          <p className="page-subtitle">
            Windows are decoded in order; the loop guard re-decodes only the bad
            ones.
          </p>
        </div>
        <span
          className={`status-pill status-pill--${backend === 'gpu' ? 'success' : 'warning'}`}
        >
          {backend === 'detecting' ? 'Detecting' : backend.toUpperCase()}
        </span>
      </header>
      {!captionDraft?.language ? (
        <Banner kind="warning" title="No language">
          Choose a language before transcribing.
        </Banner>
      ) : null}
      <Card>
        <Progress label={stage} value={progress} etaMs={eta} />
        <p className="flow-meta">
          {progress}% · {captionDraft?.language} ·{' '}
          {done ? 'Finishing the transcript' : 'Cancel stops between windows.'}
        </p>
        <div className="flow-row">
          <Button
            variant="secondary"
            onClick={() => {
              cancelled.current = true;
              void bridge().cancelTranscribe(jobId.current);
              navigate('captions-language');
            }}
          >
            Cancel
          </Button>
          {done ? (
            <span className="status-pill status-pill--success">
              <CheckCircle2 size={14} strokeWidth={1.75} aria-hidden="true" />
              Done
            </span>
          ) : null}
        </div>
      </Card>
      <Modal
        open={question}
        title="Which language is this?"
        onRequestClose={() => setQuestion(false)}
      >
        <p>
          The detector returned a Hindi, Urdu or English-mixed result. Choose
          the language to decode it as; the run is repeated with that pack.
        </p>
        {pending?.detectedLanguage ? (
          <p className="flow-meta">Detected: {pending.detectedLanguage}</p>
        ) : null}
        <div className="flow-row">
          <Button variant="secondary" onClick={() => answerLanguage('hinglish', 'hinglish')}>
            Hinglish (Roman)
          </Button>
          <Button variant="secondary" onClick={() => answerLanguage('hi', 'indic')}>
            Hindi (Devanagari)
          </Button>
          <Button variant="secondary" onClick={() => answerLanguage('ur', 'indic')}>
            Urdu
          </Button>
          <Button variant="secondary" onClick={() => answerLanguage('en', 'global')}>
            English
          </Button>
        </div>
      </Modal>
    </main>
  );
}

function CaptionsSettings() {
  const {
    captionDraft,
    setCaptionDraft,
    sequence,
    navigate,
    notify,
  } = useApp();
  const transcript = captionDraft?.transcript ?? null;
  const sequenceId = captionDraft?.sequenceId ?? sequence?.id ?? 'default';
  const guardRetries = guardRetryCount(transcript?.guardEvents ?? []);
  const uncertainWindows = captionDraft?.uncertainWindows ?? 0;
  const [flowSettings, setFlowSettings] = useState<FlowSettings>(() =>
    flowDefaults(sequence?.width, sequence?.height),
  );
  const [chunks, setChunks] = useState<Chunk[]>(transcript?.chunks ?? []);
  const [style, setStyle] = useState<CaptionStyle>(defaultStyle());
  const [presets, setPresets] = useState<PresetDocuments['captions'] | null>(null);
  const [presetId, setPresetId] = useState('clean');
  const [styleOpen, setStyleOpen] = useState(false);
  const [positionOpen, setPositionOpen] = useState(false);
  const [transcriptOpen, setTranscriptOpen] = useState(false);
  const [mergeOpen, setMergeOpen] = useState(false);
  const [mergeGap, setMergeGap] = useState(400);
  const captionPresetFile = useRef<HTMLInputElement>(null);
  const [runOpen, setRunOpen] = useState(false);
  const [runProgress, setRunProgress] = useState(0);
  const [runStage, setRunStage] = useState('Analysing');
  const [runBackup, setRunBackup] = useState<string | null>(null);
  const [runError, setRunError] = useState<string | null>(null);
  const [finished, setFinished] = useState(false);

  useEffect(() => {
    void (async () => {
      const documents = await bridge().bundledPresets();
      let merged = documents.captions;
      try {
        const user = await bridge().presetUserLoad<CaptionStyle>('captions');
        merged = {
          ...documents.captions,
          presets: [
            ...documents.captions.presets,
            ...user.presets.map((preset) => ({ ...preset, builtin: false })),
          ],
        };
      } catch (error) {
        notify(`Presets could not be loaded: ${describeError(error)}`, 'error');
      }
      setPresets(merged);
      const defaultPreset =
        merged.presets.find((preset) => preset.id === merged.defaultId) ??
        merged.presets[0];
      if (defaultPreset) {
        setPresetId(defaultPreset.id);
        setStyle(defaultPreset.value);
      }
    })();
  }, [notify]);

  useEffect(() => {
    if (!transcript) return;
    let alive = true;
    void (async () => {
      try {
        const result = await bridge().flowTranscript(
          transcript,
          captionDraft?.language ?? 'hinglish',
          flowSettings,
        );
        if (alive) setChunks(result.chunks);
      } catch (error) {
        if (alive) notify(`Re-flow failed: ${describeError(error)}`, 'error');
      }
    })();
    return () => {
      alive = false;
    };
  }, [transcript, captionDraft?.language, flowSettings, notify]);

  const reflow = async () => {
    if (!transcript) return;
    try {
      const result = await bridge().flowTranscript(
        transcript,
        captionDraft?.language ?? 'hinglish',
        flowSettings,
      );
      setChunks(result.chunks);
      notify(`${result.chunks.length} captions re-flowed.`, 'success');
    } catch (error) {
      notify(`Re-flow failed: ${describeError(error)}`, 'error');
    }
  };

  const mergeNearby = async () => {
    if (!transcript) return;
    let sessionId: string | null = null;
    try {
      const session = await bridge().editorOpen({ ...transcript, chunks });
      sessionId = session.sessionId;
      const view = await bridge().editorApply(session.sessionId, {
        kind: 'mergeNearby',
        gapMs: mergeGap,
      });
      setChunks(view.transcript.chunks);
      setCaptionDraft({
        ...(captionDraft ?? {
          transcript: null,
          language: 'hinglish',
          packId: 'hinglish',
          sequenceId,
          sequenceName: sequence?.name ?? 'Sequence',
        }),
        transcript: view.transcript,
      });
      notify(
        `${view.transcript.chunks.length} captions after merging ${view.changed}.`,
        'info',
      );
    } catch (error) {
      notify(`Merge failed: ${describeError(error)}`, 'error');
    } finally {
      if (sessionId) await bridge().editorClose(sessionId);
      setMergeOpen(false);
    }
  };

  const presetList = presets?.presets ?? [];
  const previewChunks = chunks.slice(0, 1);
  const flowPreview = chunks.slice(0, 2);
  const aspect = sequence ? sequence.width / sequence.height : 16 / 9;

  const applyStylePreset = (preset: Preset<CaptionStyle>) => {
    setPresetId(preset.id);
    setStyle(preset.value);
  };

  const saveUserCaptions = async (list: Preset<CaptionStyle>[]) => {
    return bridge().presetUserSave('captions', {
      kind: 'captions',
      schemaVersion: 1,
      presets: list,
    });
  };

  const replaceUserPresets = (saved: Preset<CaptionStyle>[]) => {
    setPresets((current) =>
      current
        ? {
            ...current,
            presets: [
              ...current.presets.filter((preset) => preset.builtin),
              ...saved,
            ],
          }
        : current,
    );
  };

  const userCaptionPresets = () =>
    (presets?.presets ?? []).filter((preset) => !preset.builtin);

  const saveCaptionPreset = (saved: CaptionStyle) => {
    const preset: Preset<CaptionStyle> = {
      id: `custom-${Date.now()}`,
      name: 'My caption style',
      builtin: false,
      schemaVersion: 1,
      value: saved,
    };
    const next = [...userCaptionPresets(), preset];
    void saveUserCaptions(next)
      .then((bundle) => {
        replaceUserPresets(bundle.presets);
        setPresetId(preset.id);
        setStyle(saved);
        notify('Saved as a custom preset.', 'success');
      })
      .catch((error) => notify(`Preset save failed: ${describeError(error)}`, 'error'));
  };

  const importCaptionPresets = async (file: File) => {
    try {
      const text = await readTextFile(file);
      const bundle = await bridge().presetImport<CaptionStyle>('captions', text);
      const imported = bundle.presets.map((preset) => ({
        ...preset,
        builtin: false,
      }));
      const byId = new Map(
        userCaptionPresets().map((preset) => [preset.id, preset]),
      );
      for (const preset of imported) {
        byId.set(preset.id, preset);
      }
      const saved = await saveUserCaptions([...byId.values()]);
      replaceUserPresets(saved.presets);
      notify(`Imported ${imported.length} preset${imported.length === 1 ? '' : 's'}.`, 'success');
    } catch (error) {
      notify(`Preset import failed: ${describeError(error)}`, 'error');
    }
  };

  const exportCaptionPresets = async () => {
    if (!presets) return;
    try {
      const userPresets = userCaptionPresets();
      const text = await bridge().presetExport('captions', {
        ...presets,
        defaultId: userPresets.some((preset) => preset.id === presetId)
          ? presetId
          : undefined,
        presets: userPresets,
      });
      const blob = new Blob([text], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = 'svaraflow-caption-presets.json';
      anchor.click();
      URL.revokeObjectURL(url);
    } catch (error) {
      notify(`Preset export failed: ${describeError(error)}`, 'error');
    }
  };

  const deleteCaptionPreset = async () => {
    const current = presets?.presets.find((preset) => preset.id === presetId);
    if (!current || current.builtin) return;
    if (!window.confirm(`Delete the preset "${current.name}"?`)) return;
    try {
      const saved = await saveUserCaptions(
        userCaptionPresets().filter((preset) => preset.id !== presetId),
      );
      replaceUserPresets(saved.presets);
      const fallback =
        presets?.presets.find((preset) => preset.builtin) ?? presets?.presets[0];
      if (fallback) {
        setPresetId(fallback.id);
        setStyle(fallback.value);
      }
      notify('Preset deleted.', 'info');
    } catch (error) {
      notify(`Preset delete failed: ${describeError(error)}`, 'error');
    }
  };

  const runCaptions = async () => {
    setRunOpen(true);
    setRunError(null);
    setRunStage('Analysing');
    setRunProgress(8);
    let backupId: string | null = null;
    try {
      await new Promise((resolve) => setTimeout(resolve, 250));
      setRunStage('Backing up');
      setRunProgress(30);
      const backup = await bridge().backupCreate();
      backupId = backup;
      setRunBackup(backup);
      await new Promise((resolve) => setTimeout(resolve, 200));
      setRunStage('Cutting');
      setRunProgress(55);
      await bridge().captionsApply({
        sequenceId: sequence?.id ?? 'current',
        chunks,
        style,
      });
      setRunProgress(100);
      setRunStage('Done');
      await new Promise((resolve) => setTimeout(resolve, 200));
      setRunOpen(false);
      setFinished(true);
    } catch (error) {
      const code = (error as { code?: string }).code;
      let suffix = '';
      if (backupId) {
        try {
          await bridge().restore(backupId);
          suffix = ' The backup was restored.';
          setRunBackup(null);
        } catch {
          suffix = ' The backup could not be restored; use Restore.';
        }
      }
      setRunError(
        (code === 'host_disconnected'
          ? stateCopy('bridgeLost')
          : code === 'disk_full'
            ? stateCopy('diskLow')
            : code === 'backup_failed'
              ? stateCopy('backupFailed')
              : describeError(error)) + suffix,
      );
    }
  };

  const cancelCaptions = async () => {
    if (runBackup) {
      await bridge().restore(runBackup);
      notify('Cancelled: the backup was restored.', 'warning');
    }
    setRunOpen(false);
  };

  const editorTranscript = useMemo(
    () => (transcript ? { ...transcript, chunks } : null),
    [transcript, chunks],
  );

  if (!transcript) {
    return (
      <main className="content">
        <Banner kind="warning" title="No transcript">
          Choose a language or import an SRT first.
        </Banner>
        <Button variant="primary" onClick={() => navigate('captions-language')}>
          Choose language
        </Button>
      </main>
    );
  }

  return (
    <main className="content flow-page">
      <header className="page-head">
        <div>
          <h1 className="page-title">Captions · Settings</h1>
          <p className="page-subtitle">
            Style the captions, tune the line flow and check the preview before
            adding them to the timeline.
          </p>
        </div>
        {captionDraft?.backend ? (
          <span
            className={`status-pill status-pill--${captionDraft.backend === 'gpu' ? 'success' : 'warning'}`}
          >
            {captionDraft.backend.toUpperCase()}
          </span>
        ) : null}
      </header>

      {captionDraft?.gpuFallback ? (
        <Banner kind="warning" title="Running on the CPU">
          {captionDraft.gpuFallback}
        </Banner>
      ) : null}

      <div className="flow-grid">
        <Card
          title="Caption style"
          help="The preview follows the sequence's aspect ratio."
          actions={
            <Button variant="secondary" onClick={() => setStyleOpen(true)}>
              Edit style
            </Button>
          }
        >
          <CaptionPreview
            style={style}
            chunks={previewChunks}
            language={captionDraft?.language ?? 'hinglish'}
            aspectRatio={aspect}
            testId="caption-preview"
          />
          <div className="preset-row">
            {presetList.map((preset) => (
              <button
                key={preset.id}
                type="button"
                className={`chip ${presetId === preset.id ? 'chip--selected' : ''}`.trim()}
                aria-pressed={presetId === preset.id}
                onClick={() => applyStylePreset(preset)}
              >
                {preset.name}
              </button>
            ))}
          </div>
          <div className="flow-row">
            <Button variant="ghost" onClick={() => setPositionOpen(true)}>
              Position & size
            </Button>
            <input
              ref={captionPresetFile}
              type="file"
              accept="application/json,.json"
              className="sr-only"
              aria-label="Import caption presets"
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (file) void importCaptionPresets(file);
                event.target.value = '';
              }}
            />
            <Button variant="ghost" onClick={() => captionPresetFile.current?.click()}>
              Import presets
            </Button>
            <Button variant="ghost" onClick={() => void exportCaptionPresets()}>
              Export presets
            </Button>
            {presets?.presets.find((preset) => preset.id === presetId)?.builtin === false ? (
              <Button variant="danger" onClick={() => void deleteCaptionPreset()}>
                Delete preset
              </Button>
            ) : null}
          </div>
        </Card>

        <Card
          title="Transcript"
          help="Hand edits lock the chunks they touch."
          actions={
            <Button variant="secondary" onClick={() => setTranscriptOpen(true)}>
              Edit transcript
            </Button>
          }
        >
          <div className="transcript-preview">
            {chunks.slice(0, 4).map((chunk) => (
              <p key={chunk.id}>{chunk.words.map((word) => word.text).join(' ')}</p>
            ))}
          </div>
          <p className="flow-meta">
            {chunks.length} captions · {guardRetries} guard{' '}
            {guardRetries === 1 ? 'retry' : 'retries'} · {uncertainWindows} uncertain{' '}
            {uncertainWindows === 1 ? 'window' : 'windows'}
          </p>
        </Card>
      </div>

      <Card
        title="Line flow"
        help="Follow speech breaks at pauses and punctuation; Strict breaks at the character limit."
        actions={
          <Button variant="secondary" onClick={reflow}>
            Re-flow
          </Button>
        }
      >
        <div className="flow-grid">
          <SegmentedControl<'follow_speech' | 'strict_chars'>
            label="Break style"
            value={flowSettings.style}
            options={[
              { value: 'follow_speech', label: 'Follow speech' },
              { value: 'strict_chars', label: 'Strict by characters' },
            ]}
            onChange={(styleValue) => setFlowSettings({ ...flowSettings, style: styleValue })}
          />
          <SegmentedControl<'1' | '2'>
            label="Lines"
            value={String(flowSettings.lines) as '1' | '2'}
            options={[
              { value: '1', label: 'One line' },
              { value: '2', label: 'Two lines' },
            ]}
            onChange={(value) => setFlowSettings({ ...flowSettings, lines: Number(value) as 1 | 2 })}
          />
        </div>
        <div className="flow-grid flow-grid--two">
          <NumberField
            label="Characters per line"
            value={flowSettings.charsPerLine}
            min={10}
            max={80}
            onValueChange={(charsPerLine) => setFlowSettings({ ...flowSettings, charsPerLine })}
          />
          <NumberField
            label="Max words per caption"
            value={flowSettings.maxWordsPerCaption}
            min={1}
            max={20}
            onValueChange={(maxWordsPerCaption) =>
              setFlowSettings({ ...flowSettings, maxWordsPerCaption })
            }
          />
          <NumberField
            label="Max duration"
            value={flowSettings.maxDurationMs}
            min={300}
            max={20_000}
            unit="ms"
            onValueChange={(maxDurationMs) => setFlowSettings({ ...flowSettings, maxDurationMs })}
          />
          <NumberField
            label="Pause sensitivity"
            value={flowSettings.pauseMs}
            min={0}
            max={2_000}
            unit="ms"
            onValueChange={(pauseMs) => setFlowSettings({ ...flowSettings, pauseMs })}
          />
          <NumberField
            label="Line gap"
            value={flowSettings.lineGapPct}
            min={0}
            max={100}
            unit="%"
            onValueChange={(lineGapPct) => setFlowSettings({ ...flowSettings, lineGapPct })}
          />
          <NumberField
            label="Gap between captions"
            value={flowSettings.minGapBetweenCaptionsMs}
            min={0}
            max={2_000}
            unit="ms"
            onValueChange={(minGapBetweenCaptionsMs) =>
              setFlowSettings({ ...flowSettings, minGapBetweenCaptionsMs })
            }
          />
        </div>
        <div className="flow-preview">
          {flowPreview.map((chunk) => (
            <span key={chunk.id}>{chunk.words.map((word) => word.text).join(' ')}</span>
          ))}
        </div>
        <div className="flow-row">
          <Toggle label="Merge nearby captions" checked={mergeOpen} onChange={setMergeOpen} />
          {mergeOpen ? (
            <NumberField
              label="Gap up to"
              value={mergeGap}
              min={0}
              max={2_000}
              unit="ms"
              onValueChange={setMergeGap}
            />
          ) : null}
          {mergeOpen ? (
            <Button variant="secondary" onClick={() => void mergeNearby()}>
              Merge
            </Button>
          ) : null}
        </div>
      </Card>

      <footer className="flow-actions">
        <span className="flow-actions__hint">{chunks.length} captions ready.</span>
        <span />
        <Button variant="primary" onClick={() => void runCaptions()}>
          <CaptionsIcon size={16} strokeWidth={1.75} aria-hidden="true" />
          Add captions
        </Button>
      </footer>

      <StyleEditor
        open={styleOpen}
        style={style}
        language={captionDraft?.language ?? 'hinglish'}
        chunks={previewChunks}
        onChange={setStyle}
        onClose={() => setStyleOpen(false)}
        onApply={() => {
          setStyleOpen(false);
          notify('Style applied.', 'success');
        }}
        onSavePreset={(saved) => {
          saveCaptionPreset(saved);
        }}
      />
      <PositionSize
        open={positionOpen}
        style={style}
        language={captionDraft?.language ?? 'hinglish'}
        chunks={previewChunks}
        onChange={setStyle}
        onClose={() => setPositionOpen(false)}
      />
      {editorTranscript ? (
        <TranscriptEditor
          open={transcriptOpen}
          transcript={editorTranscript}
          language={captionDraft?.language ?? 'hinglish'}
          style={style}
          onSave={async (next) => {
            await bridge().saveTranscript(sequenceId, next);
            setCaptionDraft({
              ...(captionDraft ?? {
                language: 'hinglish',
                packId: 'hinglish',
                sequenceId,
                sequenceName: sequence?.name ?? 'Sequence',
              }),
              transcript: next,
            });
            setChunks(next.chunks);
          }}
          onClose={() => setTranscriptOpen(false)}
        />
      ) : null}
      <Modal
        open={runOpen}
        title="Adding captions"
        onRequestClose={() => void cancelCaptions()}
        footer={
          runError ? (
            <Button variant="secondary" onClick={() => setRunOpen(false)}>
              Close
            </Button>
          ) : (
            <Button variant="secondary" onClick={() => void cancelCaptions()}>
              Cancel
            </Button>
          )
        }
      >
        <div className="run-stages">
          {['Analysing', 'Backing up', 'Cutting', 'Done'].map((stage) => (
            <span
              key={stage}
              className={`run-stage ${
                runStage === stage ? 'run-stage--current' : ''
              }`.trim()}
            >
              {stage}
            </span>
          ))}
        </div>
        <Progress label={runStage} value={runProgress} />
        <p className="flow-meta">
          A nested sequence appears on the first free video track; the original
          sequence is never renamed. Cancel during cutting restores the backup.
        </p>
        {runError ? (
          <Banner kind="error" title="The run stopped">
            {runError}
          </Banner>
        ) : null}
      </Modal>
      <Modal
        open={finished}
        title="Finished"
        onRequestClose={() => setFinished(false)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setFinished(false)}>
              Close
            </Button>
            <Button variant="primary" onClick={() => navigate('home')}>
              Done
            </Button>
          </>
        }
      >
        <p>{chunks.length} captions were added to the nested sequence.</p>
        {runBackup ? (
          <div className="flow-row">
            <Button
              variant="secondary"
              onClick={async () => {
                await bridge().restore(runBackup);
                notify('Backup restored.', 'success');
              }}
            >
              Restore backup
            </Button>
          </div>
        ) : null}
      </Modal>
    </main>
  );
}
