import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { defaultStyle, setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';
import { stateCopy } from '../../app/ui/src/strings';
import type { PresetBundle, RestoreOutcome } from '../../app/ui/src/types';

const completedSettings = {
  schemaVersion: 1,
  reduceMotion: false,
  compute: { backend: 'auto' },
  models: { autoDownload: true, selectedPacks: ['hinglish', 'global', 'indic'] },
  updateCheck: true,
  firstRunComplete: true,
  updatePromptDismissed: false,
  acknowledgedUntestedHosts: [],
};

async function openLanguage(installed = ['hinglish', 'global', 'silero-v6']) {
  localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
  localStorage.setItem('svaraflow.packs', JSON.stringify(installed));
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole('heading', { name: 'What are we fixing today?' });
  await user.click(screen.getByText('Open Captions'));
  await screen.findByRole('heading', { name: 'Captions · Sections' });
  await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
  );
  await user.click(screen.getByRole('button', { name: 'Validate sections' }));
  await screen.findByRole('heading', { name: 'Captions · Language' });
  return user;
}

describe('Captions flow', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('saves, imports and deletes user caption presets through the preset layer', async () => {
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });

    await user.click(screen.getByRole('button', { name: 'Edit style' }));
    const styleDialog = await screen.findByRole('dialog', { name: 'Caption style' });
    await user.click(
      within(styleDialog).getByRole('button', { name: 'Apply and save as preset' }),
    );
    expect(await screen.findByRole('button', { name: 'My caption style' })).toBeInTheDocument();

    const bundle = {
      kind: 'captions',
      schemaVersion: 1,
      presets: [
        {
          id: 'imported',
          name: 'Imported',
          builtin: false,
          schemaVersion: 1,
          value: defaultStyle(),
        },
      ],
    };
    const file = new File([JSON.stringify(bundle)], 'caption-presets.json', {
      type: 'application/json',
    });
    await user.upload(screen.getByLabelText('Import caption presets'), file);
    expect(await screen.findByRole('button', { name: 'Imported' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Imported' }));
    const confirmation = vi.spyOn(window, 'confirm').mockReturnValue(false);
    await user.click(screen.getByRole('button', { name: 'Delete preset' }));
    expect(screen.getByRole('button', { name: 'Imported' })).toBeInTheDocument();
    confirmation.mockReturnValue(true);
    await user.click(screen.getByRole('button', { name: 'Delete preset' }));
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'Imported' })).not.toBeInTheDocument(),
    );
  });

  it('uses 40 characters per line for the default landscape sequence', async () => {
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(screen.getByRole('spinbutton', { name: 'Characters per line' })).toHaveValue(40);
  });

  it('asks the language question after auto detection and re-runs with a fresh job id', async () => {
    class JobBridge extends MockBridge {
      jobs: string[] = [];

      override async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ) {
        this.jobs.push(request.jobId);
        return super.transcribe(request, handlers);
      }
    }
    localStorage.setItem('svaraflow.mock-language-question', '1');
    const bridge = new JobBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Which language is this?' });
    expect(within(dialog).getByText(/Detected: hi/)).toBeInTheDocument();
    expect((await bridge.listTranscripts('mock-sequence')).transcripts).toHaveLength(0);
    await user.click(within(dialog).getByRole('button', { name: 'English' }));
    expect(
      await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(bridge.jobs).toHaveLength(2);
    expect(bridge.jobs[0]).not.toBe(bridge.jobs[1]);
    expect((await bridge.listTranscripts('mock-sequence')).transcripts).toHaveLength(1);
  });

  it('blocks Auto when the Global pack is missing', async () => {
    await openLanguage(['hinglish', 'silero-v6']);
    expect(screen.getByRole('heading', { name: 'Captions · Language' })).toBeInTheDocument();
    expect(screen.getByText(/Global pack is not/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Transcribe' })).toBeDisabled();
  });

  it('transcribes with auto detection and shows guard details', async () => {
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    expect(
      await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(await screen.findByTestId('caption-preview')).toBeInTheDocument();
    expect(screen.getByText(/guard retr/)).toBeInTheDocument();
  });

  it('re-flows, edits the style and adds captions', async () => {
    const user = await openLanguage();
    await user.click(screen.getByRole('radio', { name: 'Pick language' }));
    await user.click(screen.getByRole('option', { name: /Hinglish/ }));
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });

    await user.click(screen.getByRole('button', { name: 'Re-flow' }));
    expect(await screen.findByText(/captions re-flowed/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Edit style' }));
    const dialog = await screen.findByRole('dialog', { name: 'Caption style' });
    await user.click(within(dialog).getByRole('tab', { name: 'Text format' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Uppercase' }));
    await user.click(within(dialog).getByRole('button', { name: 'Apply style' }));
    expect(screen.queryByRole('dialog', { name: 'Caption style' })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Add captions' }));
    expect(await screen.findByRole('heading', { name: 'Finished' }, { timeout: 3000 })).toBeInTheDocument();
    expect(screen.getByText(/captions were added/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
  });

  it('imports an SRT and opens the transcript editor shell', async () => {
    const user = await openLanguage();
    const file = new File(
      ['1\n00:00:01,000 --> 00:00:02,000\nAaj hum baat karenge\n'],
      'sample.srt',
      { type: 'text/plain' },
    );
    await user.upload(screen.getByLabelText('Import SRT'), file);
    expect((await screen.findAllByText(/sample\.srt/)).length).toBeGreaterThan(0);
    await user.click(screen.getByRole('radio', { name: 'Pick language' }));
    await user.click(screen.getByRole('option', { name: /Hinglish/ }));
    expect(screen.getByRole('button', { name: /Open editor/ })).toBeEnabled();
    await user.click(screen.getByRole('button', { name: /Open editor/ }));
    expect(await screen.findByRole('heading', { name: 'Captions · Settings' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Edit transcript' }));
    const dialog = await screen.findByRole('dialog', { name: 'Transcript editor' });
    expect(dialog).toBeInTheDocument();
    expect(within(dialog).getAllByRole('button', { name: 'Hide chunk' }).length).toBeGreaterThan(0);
  });
});


describe('Captions language question', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  class QuestionBridge extends MockBridge {
    calls = 0;
    async transcribe(
      request: Parameters<MockBridge['transcribe']>[0],
      handlers: Parameters<MockBridge['transcribe']>[1],
    ): Promise<Awaited<ReturnType<MockBridge['transcribe']>>> {
      this.calls += 1;
      const outcome = await super.transcribe(request, handlers);
      if (this.calls === 1) {
        return { ...outcome, languageQuestion: true, detectedLanguage: 'hi' };
      }
      return outcome;
    }
  }

  it('routes Hindi and Urdu to the Packs screen instead of a dead run', async () => {
    const bridge = new QuestionBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Which language is this?' });
    await user.click(within(dialog).getByRole('button', { name: 'Hindi (Devanagari)' }));
    expect(await screen.findByRole('heading', { name: 'Language packs' })).toBeInTheDocument();
    expect(bridge.calls).toBe(1);
  });

  it('repeats the run with the chosen pack after an English answer', async () => {
    const bridge = new QuestionBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Which language is this?' });
    await user.click(within(dialog).getByRole('button', { name: 'English' }));
    await waitFor(() => expect(bridge.calls).toBe(2));
    expect(screen.queryByRole('heading', { name: 'Language packs' })).not.toBeInTheDocument();
  });

  it('accepts Hinglish and routes Urdu like Hindi', async () => {
    for (const [answer, expectPacks] of [
      ['Hinglish (Roman)', false],
      ['Urdu', true],
    ] as const) {
      const bridge = new QuestionBridge({ instant: true });
      setBridge(bridge);
      const user = await openLanguage();
      await user.click(screen.getByRole('button', { name: /Transcribe/ }));
      const dialog = await screen.findByRole('dialog', { name: 'Which language is this?' });
      await user.click(within(dialog).getByRole('button', { name: answer }));
      if (expectPacks) {
        expect(await screen.findByRole('heading', { name: 'Language packs' })).toBeInTheDocument();
        expect(bridge.calls).toBe(1);
      } else {
        await waitFor(() => expect(bridge.calls).toBe(2));
      }
      setBridge(null);
      cleanup();
    }
  });

  it('surfaces skipped or unreadable transcript folders', async () => {
    class SkippedBridge extends MockBridge {
      async listTranscripts(): Promise<import('../../app/ui/src/types').TranscriptList> {
        return { transcripts: [], skipped: 2, unreadable: false };
      }
    }
    setBridge(new SkippedBridge({ instant: true }));
    await openLanguage();
    expect((await screen.findAllByText(/2 transcript file\(s\) were skipped/)).length).toBeGreaterThan(0);
    expect(screen.queryByText(/No previous transcriptions/)).not.toBeInTheDocument();
    cleanup();
    class BlockedBridge extends MockBridge {
      async listTranscripts(): Promise<import('../../app/ui/src/types').TranscriptList> {
        return { transcripts: [], skipped: 0, unreadable: true };
      }
    }
    setBridge(new BlockedBridge({ instant: true }));
    await openLanguage();
    expect((await screen.findAllByText(/transcript folder could not be read/)).length).toBeGreaterThan(0);
    expect(screen.queryByText(/No previous transcriptions/)).not.toBeInTheDocument();
  });

  it('uses the sequence aspect for the default characters per line', async () => {
    class PortraitBridge extends MockBridge {
      async sequenceGet() {
        const sequence = await super.sequenceGet();
        return { ...sequence, width: 1080, height: 1920 };
      }
    }
    setBridge(new PortraitBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(screen.getByRole('spinbutton', { name: 'Characters per line' })).toHaveValue(22);
  });

  it('uses 28 characters per line for a square sequence', async () => {
    class SquareBridge extends MockBridge {
      override async sequenceGet() {
        const sequence = await super.sequenceGet();
        return { ...sequence, width: 1080, height: 1080 };
      }
    }
    setBridge(new SquareBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(screen.getByRole('spinbutton', { name: 'Characters per line' })).toHaveValue(28);
  });

  it('surfaces a rejected re-flow instead of leaving stale chunks', async () => {
    class FailingFlowBridge extends MockBridge {
      async flowTranscript(): Promise<never> {
        throw new Error('flow exploded');
      }
    }
    setBridge(new FailingFlowBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(await screen.findByText(/Re-flow failed/)).toBeInTheDocument();
  });

  it('shows the real backend as soon as the model reports it', async () => {
    class GpuBridge extends MockBridge {
      async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ): Promise<Awaited<ReturnType<MockBridge['transcribe']>>> {
        handlers.onProgress({
          stage: 'loading',
          percent: 6,
          message: 'Model ready on gpu',
          backend: 'gpu',
        });
        const outcome = await super.transcribe(request, handlers);
        return { ...outcome, backend: 'gpu' };
      }
    }
    setBridge(new GpuBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(await screen.findByText('GPU')).toBeInTheDocument();
  });

  it('reports a clean guard run without claiming re-decoded windows', async () => {
    class CleanGuardBridge extends MockBridge {
      async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ): Promise<Awaited<ReturnType<MockBridge['transcribe']>>> {
        const outcome = await super.transcribe(request, handlers);
        return {
          ...outcome,
          uncertainWindows: 0,
          transcript: { ...outcome.transcript, guardEvents: [] },
        };
      }
    }
    setBridge(new CleanGuardBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    expect(await screen.findByText(/without guard retries/)).toBeInTheDocument();
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(screen.queryByText(stateCopy('guardFired'))).not.toBeInTheDocument();
  });

  it('reports one retried window and the uncertain count', async () => {
    class RetryBridge extends MockBridge {
      async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ): Promise<Awaited<ReturnType<MockBridge['transcribe']>>> {
        const outcome = await super.transcribe(request, handlers);
        return {
          ...outcome,
          uncertainWindows: 1,
          transcript: {
            ...outcome.transcript,
            guardEvents: [
              { windowStartMs: 0, action: 'initial' },
              { windowStartMs: 0, action: 'retry_no_context' },
            ],
          },
        };
      }
    }
    setBridge(new RetryBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    expect(await screen.findByText(/Guard re-decoded 1 window/)).toBeInTheDocument();
    expect(screen.getByText(/1 window stayed uncertain/)).toBeInTheDocument();
  });

  it('shows a CPU estimate for this build before a run starts', async () => {
    await openLanguage();
    const banner = await screen.findByText('CPU only');
    expect(banner.closest('.banner')?.textContent).toContain('about 17 minutes');
  });
});

describe('Captions failure path', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('restores the backup when the caption apply fails', async () => {
    class FailingApplyBridge extends MockBridge {
      restored: string[] = [];
      async captionsApply(): Promise<{ applied: number; elapsedMs: number }> {
        throw Object.assign(new Error('apply failed'), { code: 'host_failed' });
      }
      async restore(backupId: string): Promise<void> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new FailingApplyBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    await user.click(screen.getByRole('button', { name: 'Add captions' }));
    expect(await screen.findByText(/backup was restored/)).toBeInTheDocument();
    expect(bridge.restored).toHaveLength(1);
  });
});

describe('Captions residuals', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('keeps the style and reports a failed preset save without claiming it applied', async () => {
    class SaveFailsBridge extends MockBridge {
      override async presetUserSave<T>(
        _kind: 'silence' | 'captions',
        _bundle: PresetBundle<T>,
      ): Promise<PresetBundle<T>> {
        throw Object.assign(new Error('read-only preset folder'), { code: 'preset_write' });
      }
    }
    setBridge(new SaveFailsBridge({ instant: true }));
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    await user.click(screen.getByRole('button', { name: 'Edit style' }));
    const dialog = await screen.findByRole('dialog', { name: 'Caption style' });
    await user.click(within(dialog).getByRole('tab', { name: 'Text format' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Uppercase' }));
    await user.click(within(dialog).getByRole('button', { name: 'Apply and save as preset' }));
    expect((await screen.findAllByText(/Preset save failed/)).length).toBeGreaterThan(0);
    expect(screen.getByRole('dialog', { name: 'Caption style' })).toBeInTheDocument();
    expect(screen.queryByText('Style applied.')).not.toBeInTheDocument();
  });

  it('keeps a transcript when delete is cancelled and removes it when confirmed', async () => {
    const transcript = {
      id: 'saved-1',
      name: 'Saved episode',
      source: 'generated',
      language: 'hinglish',
      pack: 'hinglish',
      chunks: [
        {
          id: 'chunk-1',
          hidden: false,
          locked: false,
          words: [{ text: 'hello', startMs: 0, endMs: 500, estimated: false }],
        },
      ],
      createdAt: '2026-12-09T00:00:00Z',
      guardEvents: [],
    };
    localStorage.setItem('svaraflow.transcripts.mock-sequence', JSON.stringify([transcript]));
    const user = await openLanguage();
    const confirmation = vi.spyOn(window, 'confirm').mockReturnValue(false);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(screen.getByText('Saved episode')).toBeInTheDocument();
    confirmation.mockReturnValue(true);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await waitFor(() =>
      expect(screen.queryByText('Saved episode')).not.toBeInTheDocument(),
    );
  });

  it('reports a zero-application result and restores the backup', async () => {
    class ZeroApplyBridge extends MockBridge {
      restored: string[] = [];
      override async captionsApply(): Promise<{ applied: number; elapsedMs: number }> {
        return { applied: 0, elapsedMs: 10 };
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restored.push(backupId);
        return super.restore(backupId);
      }
    }
    const bridge = new ZeroApplyBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    await user.click(screen.getByRole('button', { name: 'Add captions' }));
    expect(await screen.findByText(/applied 0 of/)).toBeInTheDocument();
    expect(bridge.restored).toHaveLength(1);
  });
});
