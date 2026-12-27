import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';
import type {
  AudioMap,
  Range,
  RestoreOutcome,
  RunRecord,
  RunReport,
  ScopeSelection,
  SequenceUsage,
  SilenceResult,
  SilenceRunRequest,
} from '../../app/ui/src/types';

const completedSettings = {
  schemaVersion: 1,
  reduceMotion: false,
  compute: { backend: 'auto' },
  models: { autoDownload: true, selectedPacks: [] },
  updateCheck: true,
  firstRunComplete: true,
  updatePromptDismissed: false,
  acknowledgedUntestedHosts: [],
};

async function openSilences() {
  localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole('heading', { name: 'What are we fixing today?' });
  await user.click(screen.getByText('Open Silences'));
  await screen.findByRole('heading', { name: 'Silences · Sections' });
  return user;
}

describe('Silences flow', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
    vi.unstubAllGlobals();
  });

  it('offers restore from the run journal on the next app start after a crash', async () => {
    const pending: RunRecord = {
      id: 'journal-1',
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId: 'backup-journal',
      at: '2026-12-20T00:00:00Z',
      restoreAvailable: true,
    };
    localStorage.setItem('svaraflow.pending-restore', JSON.stringify(pending));
    class JournalBridge extends MockBridge {
      restored: string[] = [];
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new JournalBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    expect(await screen.findByText('A run was interrupted')).toBeInTheDocument();
    expect(
      screen.getByText(/Restore the backup made before cutting/),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Restore now' }));
    expect(await screen.findByText(/Restored Podcast episode 12/)).toBeInTheDocument();
    expect(bridge.restored).toEqual(['backup-journal']);
    expect(localStorage.getItem('svaraflow.pending-restore')).toBeNull();
  });

  it('offers restore on the home screen on the next app start after a crash', async () => {
    const pending: RunRecord = {
      id: 'journal-home',
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId: 'backup-journal-home',
      at: '2026-12-20T00:00:00Z',
      restoreAvailable: true,
    };
    localStorage.setItem('svaraflow.pending-restore', JSON.stringify(pending));
    localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
    class HomeJournalBridge extends MockBridge {
      restored: string[] = [];
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new HomeJournalBridge({ instant: true });
    setBridge(bridge);
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    expect(await screen.findByText('A run was interrupted')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Restore now' }));
    expect(await screen.findByText(/Restored Podcast episode 12/)).toBeInTheDocument();
    expect(bridge.restored).toEqual(['backup-journal-home']);
    expect(localStorage.getItem('svaraflow.pending-restore')).toBeNull();
  });

  it('tells the user when restore had to rebuild a graphic from a template', async () => {
    const pending: RunRecord = {
      id: 'journal-rebuilt',
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId: 'backup-journal-rebuilt',
      at: '2026-12-26T00:00:00Z',
      restoreAvailable: true,
    };
    localStorage.setItem('svaraflow.pending-restore', JSON.stringify(pending));
    class RebuiltBridge extends MockBridge {
      override async restore(backupId: string): Promise<RestoreOutcome> {
        await super.restore(backupId);
        return { rebuiltGraphics: 1 };
      }
    }
    setBridge(new RebuiltBridge({ instant: true }));
    const user = await openSilences();
    expect(await screen.findByText('A run was interrupted')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Restore now' }));
    expect(await screen.findByText(/Restored Podcast episode 12/)).toBeInTheDocument();
    expect(
      await screen.findByText(/graphic could not be kept and was rebuilt from a template/),
    ).toBeInTheDocument();
  });

  it('blocks a new run while an unfinished cut journal exists for the sequence', async () => {
    const pending: RunRecord = {
      id: 'journal-block',
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      sequenceId: 'mock-sequence',
      backupId: 'backup-journal-block',
      at: '2026-12-20T00:00:00Z',
      restoreAvailable: true,
    };
    localStorage.setItem('svaraflow.pending-restore', JSON.stringify(pending));
    class BlockedRunBridge extends MockBridge {
      runCalls = 0;
      override async silenceRun(
        ...args: Parameters<MockBridge['silenceRun']>
      ): ReturnType<MockBridge['silenceRun']> {
        this.runCalls += 1;
        return super.silenceRun(...args);
      }
    }
    const bridge = new BlockedRunBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText(/unfinished cut was recorded for this sequence/i),
    ).toBeInTheDocument();
    expect(bridge.runCalls).toBe(0);
  });

  it('requires a scope before validating sections', async () => {
    const user = await openSilences();
    const validate = screen.getByRole('button', { name: 'Validate sections' });
    expect(validate).toBeDisabled();
    expect(screen.getAllByText('Please define audio sections').length).toBeGreaterThan(0);
    expect(screen.getByText(/A selected track is locked/)).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'In/Out points' }));
    expect(validate).toBeEnabled();
    await user.click(screen.getByRole('button', { name: 'Clear selection' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled(),
    );
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(
      within(screen.getByRole('radiogroup', { name: /Track mode for A1/ })).getByRole(
        'radio',
        { name: 'Analyse' },
      ),
    );
    await user.click(validate);
    expect(await screen.findByRole('heading', { name: 'Silences · Settings' })).toBeInTheDocument();
  });

  it('requires at least one Analyse audio track and keeps locked tracks untouched', async () => {
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    const a1Modes = screen.getByRole('radiogroup', { name: /Track mode for A1/ });
    const a2Modes = screen.getByRole('radiogroup', { name: /Track mode for A2/ });
    expect(within(a2Modes).getByRole('radio', { name: 'Leave untouched' })).toBeChecked();
    expect(within(a2Modes).getByRole('radio', { name: 'Follow' })).toBeDisabled();
    await user.click(within(a1Modes).getByRole('radio', { name: 'Follow' }));
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();
    await user.click(within(a1Modes).getByRole('radio', { name: 'Analyse' }));
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled();
  });

  it('updates the preview, switches to Custom on a timing edit and analyses quickly', async () => {
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    expect(await screen.findByTestId('analysis-ms')).toHaveTextContent(/Re-analysis/);
    await waitFor(() => {
      const text = screen.getByTestId('analysis-ms').textContent ?? '';
      const value = Number(/Re-analysis ([\d.]+) ms/.exec(text)?.[1] ?? 9999);
      expect(value).toBeLessThan(150);
    });
    expect(await screen.findByText(/^\d+ silence/)).toBeInTheDocument();
    const margin = screen.getByRole('spinbutton', { name: 'Margin before' });
    await user.clear(margin);
    await user.type(margin, '80');
    await user.tab();
    expect(screen.queryByRole('button', { name: 'Jumpy' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
  });

  it('exposes playback speeds, skip silences and the play toggle', async () => {
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    const speed = screen.getByRole('button', { name: '×1.5' });
    await user.click(speed);
    expect(speed).toHaveAttribute('aria-pressed', 'true');
    const skip = screen.getByRole('switch', { name: 'Skip silences' });
    await user.click(skip);
    expect(skip).toBeChecked();
    await user.click(screen.getByRole('button', { name: 'Play preview' }));
    expect(await screen.findByRole('button', { name: 'Pause preview' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Pause preview' }));
    expect(await screen.findByRole('button', { name: 'Play preview' })).toBeInTheDocument();
  });

  it('runs the cut, shows the finish dialog and can restore from history', async () => {
    // The run dialog has four staged delays; a hosted Linux runner needs more
    // than the default 5 s.
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(await screen.findByRole('heading', { name: 'Cutting silences' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.getByText(/saved you/)).toBeInTheDocument();
    await user.click(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }),
    );
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByRole('heading', { name: 'Silences · Sections' })).toBeInTheDocument();
    expect(await screen.findByText('Previous runs')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Restore' }));
    expect(await screen.findByText(/Restored/)).toBeInTheDocument();
  }, 15_000);

  it('restores the backup from the finish dialog', async () => {
    class FinishRestoreBridge extends MockBridge {
      restored: string[] = [];
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new FinishRestoreBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 });
    const dialog = screen.getByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Restore backup' }));
    expect(await within(dialog).findByRole('button', { name: 'Backup restored' })).toBeInTheDocument();
    expect(bridge.restored).toHaveLength(1);
  }, 15_000);

  it('cancels before cutting without a finish dialog', async () => {
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await screen.findByRole('heading', { name: 'Cutting silences' });
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Cutting silences' })).not.toBeInTheDocument(),
    );
    expect(screen.queryByRole('heading', { name: 'Finished' })).not.toBeInTheDocument();
  }, 15_000);

  it('keeps Validate disabled when the host returns no range', async () => {
    class NoRangeBridge extends MockBridge {
      async scopeGet(mode: ScopeSelection['mode']): Promise<ScopeSelection> {
        return { mode, ranges: [], trackIds: ['A1'], selectedClipIds: [] };
      }
    }
    setBridge(new NoRangeBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    expect(
      await screen.findByText(/Choose a scope and at least one audio track/),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();
  });

  it('clears the preview and keeps Cut disabled when the selected tracks have no audio', async () => {
    class EmptyMapBridge extends MockBridge {
      empty = false;
      async audioMap(trackIds: string[]): Promise<AudioMap> {
        if (this.empty) return { durationMs: 0, clips: [] };
        return super.audioMap(trackIds);
      }
    }
    const bridge = new EmptyMapBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    bridge.empty = true;
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    expect(await screen.findByText(/no audio/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cut silences' })).toBeDisabled();
  });

  it('sends the selected in/out scope and analyses timeline-relative ranges on a five second start', async () => {
    class RecordingBridge extends MockBridge {
      requests: SilenceRunRequest[] = [];
      analyses: Range[][] = [];
      override async analyzeSilenceMap(
        clips: Parameters<MockBridge['analyzeSilenceMap']>[0],
        range: Range,
        settings: Parameters<MockBridge['analyzeSilenceMap']>[2],
      ) {
        const result = await super.analyzeSilenceMap(clips, range, settings);
        this.analyses.push(result.remove);
        return result;
      }
      override async silenceRun(
        _jobId: string,
        request: SilenceRunRequest,
      ): Promise<RunReport> {
        this.requests.push(request);
        return this.runReport('completed', { backupId: 'backup-scope' });
      }
    }
    const bridge = new RecordingBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'In/Out points' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 });
    expect(bridge.requests).toHaveLength(1);
    expect(bridge.requests[0].scope).toBe('inout');
    expect(bridge.requests[0].trackModes.length).toBeGreaterThan(0);
    expect(bridge.analyses[0].length).toBeGreaterThan(0);
  }, 15_000);

  it('clears the result and keeps Cut disabled when analysis fails', async () => {
    class FailingAnalysisBridge extends MockBridge {
      async analyzeSilenceMap(): Promise<SilenceResult> {
        throw new Error('analysis boom');
      }
    }
    setBridge(new FailingAnalysisBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    expect(await screen.findByText(/Analysis failed/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cut silences' })).toBeDisabled();
  });

  it('analyses every scope range, not only the first', async () => {
    class TwoRangeBridge extends MockBridge {
      analysed: Range[] = [];
      async scopeGet(mode: ScopeSelection['mode']): Promise<ScopeSelection> {
        return {
          mode,
          ranges: [
            { startMs: 0, endMs: 2_000 },
            { startMs: 5_000, endMs: 7_000 },
          ],
          trackIds: ['A1'],
          selectedClipIds: [],
        };
      }
      async analyzeSilenceMap(
        clips: Parameters<MockBridge['analyzeSilenceMap']>[0],
        range: Range,
        settings: Parameters<MockBridge['analyzeSilenceMap']>[2],
      ): Promise<SilenceResult> {
        this.analysed.push(range);
        return super.analyzeSilenceMap(clips, range, settings);
      }
    }
    const bridge = new TwoRangeBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await waitFor(() => expect(bridge.analysed.length).toBe(2));
    expect(bridge.analysed).toContainEqual({ startMs: 0, endMs: 2_000 });
    expect(bridge.analysed).toContainEqual({ startMs: 5_000, endMs: 7_000 });
  });

  it('skips a 50 ms removal at double speed on the real audio element', async () => {
    class FakeAudio {
      static last: FakeAudio | null = null;
      currentTime = 0;
      playbackRate = 1;
      preload = '';
      paused = true;
      ended = false;
      constructor(public src: string) {
        FakeAudio.last = this;
      }
      play(): Promise<void> {
        this.paused = false;
        return Promise.resolve();
      }
      pause(): void {
        this.paused = true;
      }
    }
    vi.stubGlobal('Audio', FakeAudio);
    class FixedBridge extends MockBridge {
      async playbackUrl(): Promise<string | null> {
        return 'asset://fake-preview.wav';
      }
      async analyzeSilenceMap(): Promise<SilenceResult> {
        return {
          keep: [],
          remove: [{ startMs: 250, endMs: 300 }],
          savedMs: 50,
          detectedDb: -40,
          thresholdFallback: false,
          mode: 'remove',
        };
      }
    }
    setBridge(new FixedBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: '×2' }));
    await user.click(screen.getByRole('switch', { name: 'Skip silences' }));
    await user.click(screen.getByRole('button', { name: 'Play preview' }));
    await screen.findByRole('button', { name: 'Pause preview' });
    const audio = FakeAudio.last;
    expect(audio).not.toBeNull();
    audio!.currentTime = 0.21;
    await waitFor(() => expect(audio!.currentTime).toBeCloseTo(0.3, 3), {
      timeout: 1000,
    });
  }, 15_000);
});

describe('Silences apply results', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('stops during cutting, restores the backup automatically and reports it', async () => {
    class CancelDuringCutBridge extends MockBridge {
      restored: string[] = [];
      override async silenceRun(
        jobId: string,
        _request: SilenceRunRequest,
        handlers: { onProgress: (progress: { jobId: string; stage: string; percent: number; backupId?: string | null }) => void },
      ): Promise<RunReport> {
        handlers.onProgress({ jobId, stage: 'backed_up', percent: 49, backupId: 'backup-cut' });
        handlers.onProgress({ jobId, stage: 'cutting', percent: 55, backupId: 'backup-cut' });
        return this.runReport('cancelled', {
          backupId: 'backup-cut',
          restoreOffered: true,
          batchesApplied: 1,
        });
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new CancelDuringCutBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText(/Backup restored\./, {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(bridge.restored).toEqual(['backup-cut']);
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Cutting silences' })).not.toBeInTheDocument(),
    );
    expect(screen.queryByRole('heading', { name: 'Finished' })).not.toBeInTheDocument();
  }, 15_000);

  it('asks before cutting a sequence used in other sequences and allows continuing', async () => {
    class UsageBridge extends MockBridge {
      runs = 0;
      override async sequenceUsage(): Promise<SequenceUsage> {
        return { containingCount: 2, scannedCount: 7, capped: true, elapsedMs: 2 };
      }
      override async silenceRun(
        _jobId: string,
        _request: SilenceRunRequest,
      ): Promise<RunReport> {
        this.runs += 1;
        return this.runReport('completed', { backupId: 'backup-usage' });
      }
    }
    const bridge = new UsageBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(await screen.findByText('Timeline used elsewhere')).toBeInTheDocument();
    expect(
      screen.getByText('Used in at least 2 other timelines; their clips keep the old length.'),
    ).toBeInTheDocument();
    expect(bridge.runs).toBe(0);
    await user.click(screen.getByRole('button', { name: 'Cut anyway' }));
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
    expect(bridge.runs).toBe(1);
  }, 15_000);

  it('shows the memory warning before Cut and allows continuing', async () => {
    localStorage.setItem('svaraflow.mock-memory-warning', '1');
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(await screen.findByText('Memory warning')).toBeInTheDocument();
    expect(
      screen.getByText(/Premiere is using 12\.0 GB\. This run may need about \d+\.\d GB more\. Save and restart Premiere first, or continue\./),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
  }, 15_000);

  it('disables Cut with a clear message when QE is missing but keeps restore available', async () => {
    class NoQeBridge extends MockBridge {
      override async hostConnection() {
        return {
          connected: true,
          host: {
            id: 'premiere' as const,
            name: 'Adobe Premiere Pro',
            version: '26.5.2',
            status: 'ready' as const,
            note: '',
          },
          capabilities: { qe: false, razor: false, addTransition: false, hostRender: true },
        };
      }
    }
    setBridge(new NoQeBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    expect(screen.getByRole('button', { name: 'Cut silences' })).toBeDisabled();
    expect(
      screen.getAllByText(/does not expose Quick Edit\. Cutting is disabled; reading and restore still work\./).length,
    ).toBeGreaterThan(0);
  });

  it('offers the stable cut with no UXP or fast-cut option when only CEP is connected', async () => {
    class NoUxpBridge extends MockBridge {
      override async hostConnection() {
        return {
          connected: true,
          host: {
            id: 'premiere' as const,
            name: 'Adobe Premiere Pro',
            version: '26.5.2',
            status: 'ready' as const,
            note: '',
          },
          capabilities: { qe: true, razor: true, addTransition: true, hostRender: true },
          components: ['cep' as const],
        };
      }
    }
    setBridge(new NoUxpBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    expect(screen.queryByText(/Slower cut path/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/UXP|fast cut|faster cut|Quick Edit fallback/i)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cut silences' })).toBeEnabled();
  });

  it('offers the same stable cut and shows no fast-cut option when UXP is connected', async () => {
    class WithUxpBridge extends MockBridge {
      override async hostConnection() {
        return {
          connected: true,
          host: {
            id: 'premiere' as const,
            name: 'Adobe Premiere Pro',
            version: '26.5.2',
            status: 'ready' as const,
            note: '',
          },
          capabilities: { qe: true, razor: true, addTransition: true, hostRender: true },
          components: ['cep' as const, 'uxp' as const],
        };
      }
    }
    setBridge(new WithUxpBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    expect(screen.queryByText(/Slower cut path/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/UXP|fast cut|faster cut|Quick Edit fallback/i)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cut silences' })).toBeEnabled();
  });

  it('shows no fast or slower path notice in the finish dialog after a completed run', async () => {
    class FallbackReportBridge extends MockBridge {
      override async silenceRun(): Promise<RunReport> {
        return {
          ...this.runReport('completed', { backupId: 'backup-fallback-runtime' }),
          cutPath: 'fallback',
        };
      }
    }
    setBridge(new FallbackReportBridge({ instant: true }));
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(await screen.findByRole('heading', { name: 'Finished' })).toBeInTheDocument();
    expect(screen.queryByText(/Slower cut path/i)).not.toBeInTheDocument();
    expect(screen.queryByText(/UXP|fast cut|faster cut|Quick Edit fallback/i)).not.toBeInTheDocument();
  }, 15_000);

  it('restores the backup automatically when the bridge returns after a lost bridge', async () => {
    class LostBridge extends MockBridge {
      restoreCalls = 0;
      override async silenceRun(
        jobId: string,
        _request: SilenceRunRequest,
        handlers: { onProgress: (progress: { jobId: string; stage: string; percent: number; backupId?: string | null }) => void },
      ): Promise<RunReport> {
        handlers.onProgress({ jobId, stage: 'backed_up', percent: 49, backupId: 'backup-lost' });
        await new Promise((resolve) => setTimeout(resolve, 20));
        throw Object.assign(new Error('bridge lost'), { code: 'host_disconnected' });
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restoreCalls += 1;
        if (this.restoreCalls === 1) {
          throw Object.assign(new Error('still disconnected'), { code: 'host_disconnected' });
        }
        return super.restore(backupId);
      }
    }
    const bridge = new LostBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await waitFor(() => expect(bridge.restoreCalls).toBeGreaterThanOrEqual(1));
    await waitFor(
      () => expect(bridge.restoreCalls).toBeGreaterThanOrEqual(2),
      { timeout: 5000 },
    );
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Cutting silences' })).not.toBeInTheDocument(),
    );
    expect(localStorage.getItem('svaraflow.pending-restore')).toBeNull();
  }, 15_000);

  it('waits on a host timeout with a clear dialog message and Retry or Cancel', async () => {
    class TimeoutBridge extends MockBridge {
      attempts = 0;
      override async silenceRun(): Promise<RunReport> {
        this.attempts += 1;
        if (this.attempts === 1) {
          return this.runReport('timedOut', {
            errorCode: 'host_timeout',
            errorMessage: 'timed out',
            backupId: 'backup-timeout',
            restoreOffered: true,
          });
        }
        return this.runReport('completed', { backupId: 'backup-timeout-2' });
      }
    }
    const bridge = new TimeoutBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText(
        'Premiere is showing a dialog - close it and try again',
      ),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
    expect(bridge.attempts).toBe(2);
  }, 15_000);

  it('reports a blocked host preflight without restoring or cutting anything', async () => {
    class PreflightTimeoutBridge extends MockBridge {
      attempts = 0;
      restores = 0;
      override async silenceRun(): Promise<RunReport> {
        this.attempts += 1;
        throw Object.assign(
          new Error('Premiere is showing a dialog - close it and try again'),
          { code: 'host_timeout' },
        );
      }
      override async restore(backupId: string): Promise<void> {
        this.restores += 1;
        return super.restore(backupId);
      }
    }
    const bridge = new PreflightTimeoutBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText(
        'Premiere is showing a dialog - close it and try again',
      ),
    ).toBeInTheDocument();
    expect(bridge.attempts).toBe(1);
    expect(bridge.restores).toBe(0);
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Finished' })).not.toBeInTheDocument();
  }, 15_000);

  it('reports a modal dialog while preparing Cut and retries after it closes', async () => {
    class PreCutTimeoutBridge extends MockBridge {
      usageCalls = 0;
      runs = 0;
      restores = 0;
      override async sequenceUsage(): Promise<SequenceUsage> {
        this.usageCalls += 1;
        if (this.usageCalls === 1) {
          throw Object.assign(
            new Error('Premiere is showing a dialog - close it and try again'),
            { code: 'host_timeout' },
          );
        }
        return super.sequenceUsage();
      }
      override async silenceRun(): Promise<RunReport> {
        this.runs += 1;
        return this.runReport('completed', { backupId: 'backup-after-dialog' });
      }
      override async restore(backupId: string): Promise<void> {
        this.restores += 1;
        return super.restore(backupId);
      }
    }
    const bridge = new PreCutTimeoutBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText('Premiere is showing a dialog - close it and try again'),
    ).toBeInTheDocument();
    expect(screen.getByText('Premiere is showing a dialog')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
    expect(bridge.usageCalls).toBe(1);
    expect(bridge.runs).toBe(0);
    expect(bridge.restores).toBe(0);
    expect(screen.queryByRole('heading', { name: 'Finished' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
    expect(bridge.usageCalls).toBe(2);
    expect(bridge.runs).toBe(1);
    expect(bridge.restores).toBe(0);
  }, 15_000);

  it('sends per-track Follow and Leave untouched modes to the run request', async () => {
    class ModeBridge extends MockBridge {
      requests: SilenceRunRequest[] = [];
      override async silenceRun(
        _jobId: string,
        request: SilenceRunRequest,
      ): Promise<RunReport> {
        this.requests.push(request);
        return this.runReport('completed', { backupId: 'backup-modes' });
      }
    }
    const bridge = new ModeBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(
      within(screen.getByRole('radiogroup', { name: /Track mode for V1/ })).getByRole(
        'radio',
        { name: 'Leave untouched' },
      ),
    );
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 });
    expect(bridge.requests).toHaveLength(1);
    expect(bridge.requests[0].trackModes).toEqual(
      expect.arrayContaining([
        { trackId: 'V1', mode: 'untouched' },
        { trackId: 'A1', mode: 'analyse' },
        { trackId: 'A2', mode: 'untouched' },
      ]),
    );
  }, 15_000);

  it('offers Restore backup on a state mismatch and keeps the restored toast', async () => {
    class MismatchBridge extends MockBridge {
      restored: string[] = [];
      override async silenceRun(): Promise<RunReport> {
        return this.runReport('failed', {
          errorCode: 'state_mismatch',
          errorMessage: 'clip count changed on audio 0',
          backupId: 'backup-mismatch',
          restoreOffered: true,
        });
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new MismatchBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await user.click(await screen.findByRole('button', { name: 'Restore backup' }));
    expect(
      await screen.findByText(/The cut failed: the backup was restored\./),
    ).toBeInTheDocument();
    expect(screen.queryByText(/cancelled before the cuts/)).not.toBeInTheDocument();
    expect(bridge.restored).toEqual(['backup-mismatch']);
  }, 15_000);

  it('auto-restores a host_disconnected failed report without replacing the toast', async () => {
    class DisconnectedReportBridge extends MockBridge {
      restored: string[] = [];
      override async silenceRun(): Promise<RunReport> {
        return this.runReport('failed', {
          errorCode: 'host_disconnected',
          errorMessage: 'the bridge connection closed',
          backupId: 'backup-report-lost',
          restoreOffered: true,
        });
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new DisconnectedReportBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: /Silences/ });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await waitFor(() => expect(bridge.restored).toEqual(['backup-report-lost']));
    expect(await screen.findByText(/Backup restored\./)).toBeInTheDocument();
    expect(screen.queryByText(/cancelled before the cuts/)).not.toBeInTheDocument();
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: 'Cutting silences' })).not.toBeInTheDocument(),
    );
  }, 15_000);
});
