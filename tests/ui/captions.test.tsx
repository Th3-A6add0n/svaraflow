import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { defaultStyle, MockBridge, setBridge } from '../../app/ui/src/bridge';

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

  it('asks the language question after auto detection and re-runs with the answer', async () => {
    class QuestionBridge extends MockBridge {
      runs = 0;

      override async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ) {
        this.runs += 1;
        const outcome = await super.transcribe(request, handlers);
        return this.runs === 1
          ? { ...outcome, languageQuestion: true, detectedLanguage: 'hi' }
          : outcome;
      }
    }
    const bridge = new QuestionBridge({ instant: true });
    setBridge(bridge);
    const user = await openLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Which language is this?' });
    expect(within(dialog).getByText(/Detected: hi/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'English' }));
    expect(
      await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 }),
    ).toBeInTheDocument();
    expect(bridge.runs).toBe(2);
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
    expect(screen.getByText(/guard action/)).toBeInTheDocument();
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
