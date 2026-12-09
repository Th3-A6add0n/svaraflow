import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';
import type { AudioMap, Range, ScopeSelection, SilenceResult } from '../../app/ui/src/types';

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
    await user.click(screen.getByLabelText('Include A1 · Dialogue'));
    await user.click(validate);
    expect(await screen.findByRole('heading', { name: 'Silences · Settings' })).toBeInTheDocument();
  });

  it('requires at least one checked host track before validating', async () => {
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
    await user.click(screen.getByLabelText('Include A1 · Dialogue'));
    await user.click(screen.getByLabelText('Include A2 · Music'));
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();
    await user.click(screen.getByLabelText('Include A2 · Music'));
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

  it('sends timeline-absolute removals for a scope that starts at five seconds', async () => {
    class RecordingBridge extends MockBridge {
      cuts: Range[][] = [];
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
      async cutApply(
        backupId: string,
        ranges: Range[],
      ): Promise<{ applied: number; elapsedMs: number }> {
        this.cuts.push(ranges);
        return super.cutApply(backupId, ranges);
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
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 });
    expect(bridge.cuts).toHaveLength(1);
    expect(bridge.cuts[0].length).toBeGreaterThan(0);
    expect(bridge.analyses[0].length).toBeGreaterThan(0);
    expect(bridge.cuts[0][0].startMs).toBe(bridge.analyses[0][0].startMs + 5_000);
    expect(bridge.cuts[0][0].endMs).toBe(bridge.analyses[0][0].endMs + 5_000);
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

  it('reports a partial application and restores the backup', async () => {
    class PartialBridge extends MockBridge {
      restored: string[] = [];
      override async cutApply(
        _backupId: string,
        ranges: Range[],
      ): Promise<{ applied: number; elapsedMs: number }> {
        return { applied: Math.max(0, ranges.length - 1), elapsedMs: 10 };
      }
      override async restore(backupId: string): Promise<void> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new PartialBridge({ instant: true });
    setBridge(bridge);
    const user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByRole('button', { name: 'Validate sections' }));
    await screen.findByRole('heading', { name: 'Silences · Settings' });
    await screen.findByText(/will be removed/);
    await user.click(screen.getByRole('button', { name: 'Cut silences' }));
    expect(
      await screen.findByText(/applied \d+ of \d+ cuts/, {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(bridge.restored).toHaveLength(1);
  }, 15_000);
});
