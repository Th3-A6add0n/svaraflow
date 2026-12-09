import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';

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

function completeSettings() {
  localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
}

describe('screens against the mock bridge', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('opens Home, navigates to Silences and goes back', async () => {
    completeSettings();
    const user = userEvent.setup();
    render(<App />);
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
    await user.click(screen.getByText('Open Silences'));
    expect(await screen.findByRole('heading', { name: 'Silences · Sections' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
  });

  it('walks through the first-run wizard and saves completion', async () => {
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'Set up SvaraFlow' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Continue/ }));
    expect(await screen.findByRole('heading', { name: 'Hosts found' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Continue/ }));
    expect(await screen.findByRole('heading', { name: 'Adobe Premiere Pro' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Install Premiere bridge' }));
    expect(await screen.findByText('Bridge ready')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Continue/ }));
    expect(await screen.findByRole('heading', { name: 'Language models' })).toBeInTheDocument();
    await user.click(screen.getByText('Licence text · Apache-2.0'));
    expect(
      screen.getByText(/Oriserve Whisper-Hindi2Hinglish-Apex weights, Apache-2.0/),
    ).toBeVisible();
    await user.click(screen.getByRole('button', { name: /Download and continue/ }));
    expect(await screen.findByRole('heading', { name: 'You are set' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Open Home' }));
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem('svaraflow.settings') ?? '{}');
      expect(stored.firstRunComplete).toBe(true);
    });
  });

  it('downloads, verifies and deletes a pack from Settings', async () => {
    completeSettings();
    const user = userEvent.setup();
    render(<App />);
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    expect(await screen.findByRole('heading', { name: 'Settings' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Manage packs' }));
    expect(await screen.findByRole('heading', { name: 'Language packs' })).toBeInTheDocument();

    const hinglish = screen.getByRole('heading', { name: 'Hinglish' }).closest('section');
    expect(hinglish).not.toBeNull();
    const card = within(hinglish as HTMLElement);
    await user.click(card.getByRole('button', { name: 'Download' }));
    expect(await card.findByText('Installed')).toBeInTheDocument();
    await user.click(card.getByRole('button', { name: 'Verify' }));
    expect(await screen.findByText(/passed its checksum/)).toBeInTheDocument();
    const confirmation = vi.spyOn(window, 'confirm').mockReturnValue(false);
    await user.click(card.getByRole('button', { name: 'Delete' }));
    expect(card.getByRole('button', { name: 'Verify' })).toBeInTheDocument();
    confirmation.mockReturnValue(true);
    await user.click(card.getByRole('button', { name: 'Delete' }));
    expect(await card.findByRole('button', { name: 'Download' })).toBeInTheDocument();
  });

  it('shows the pack licence text and source link', async () => {
    completeSettings();
    const user = userEvent.setup();
    render(<App />);
    expect(
      await screen.findByRole('heading', { name: 'What are we fixing today?' }),
    ).toBeInTheDocument();
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await user.click(await screen.findByRole('button', { name: 'Manage packs' }));
    const hinglish = (await screen.findByRole('heading', { name: 'Hinglish' })).closest('section');
    expect(hinglish).not.toBeNull();
    const card = within(hinglish as HTMLElement);
    await user.click(card.getByText(/Licence · Apache-2.0/));
    expect(
      card.getByText(/Oriserve Whisper-Hindi2Hinglish-Apex weights, Apache-2.0/),
    ).toBeVisible();
    expect(
      card.getByRole('link', { name: /huggingface\.co\/Oriserve/ }),
    ).toHaveAttribute('href', 'https://huggingface.co/Oriserve/Whisper-Hindi2Hinglish-Apex');
  });

  async function openModelsStep() {
    const user = userEvent.setup();
    render(<App />);
    expect(await screen.findByRole('heading', { name: 'Set up SvaraFlow' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Hosts found' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Adobe Premiere Pro' });
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await screen.findByRole('heading', { name: 'Language models' });
    return user;
  }

  it('auto-selects and downloads Hinglish, Global and Silero', async () => {
    class RecordingBridge extends MockBridge {
      downloads: string[] = [];

      async downloadPack(
        id: string,
        handlers: Parameters<MockBridge['downloadPack']>[1],
      ) {
        this.downloads.push(id);
        return super.downloadPack(id, handlers);
      }
    }
    const recording = new RecordingBridge({ instant: true });
    setBridge(recording);
    const user = await openModelsStep();
    expect(screen.getByText(/1\.6 GB/)).toBeInTheDocument();
    expect(screen.getByText(/shared runtime/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Download and continue/ }));
    expect(await screen.findByRole('heading', { name: 'You are set' })).toBeInTheDocument();
    expect(recording.downloads).toEqual(['hinglish', 'global', 'silero-v6']);
  });

  it('skips model downloads without calling the bridge', async () => {
    class RecordingBridge extends MockBridge {
      downloads: string[] = [];

      async downloadPack(
        id: string,
        handlers: Parameters<MockBridge['downloadPack']>[1],
      ) {
        this.downloads.push(id);
        return super.downloadPack(id, handlers);
      }
    }
    const recording = new RecordingBridge({ instant: true });
    setBridge(recording);
    const user = await openModelsStep();
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    expect(await screen.findByRole('heading', { name: 'You are set' })).toBeInTheDocument();
    expect(recording.downloads).toEqual([]);
  });

  it('keeps the wizard on a failed pack, clears its progress and continues', async () => {
    class FailingBridge extends MockBridge {
      async downloadPack(
        id: string,
        handlers: Parameters<MockBridge['downloadPack']>[1],
      ) {
        if (id === 'silero-v6') {
          const error = new Error('offline') as Error & { code: string };
          error.code = 'download_failed';
          throw error;
        }
        return super.downloadPack(id, handlers);
      }
    }
    setBridge(new FailingBridge({ instant: true }));
    const user = await openModelsStep();
    await user.click(screen.getByRole('button', { name: /Download and continue/ }));
    expect(await screen.findByText('Speech detector failed')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Language models' })).toBeInTheDocument();
    expect(screen.queryByText(/Downloading file|Checking SHA-256/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Skip for now' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByRole('heading', { name: 'You are set' })).toBeInTheDocument();
  });

  it('opens the wizard in Manual when auto download is off', async () => {
    localStorage.setItem(
      'svaraflow.settings',
      JSON.stringify({
        ...completedSettings,
        firstRunComplete: false,
        models: { autoDownload: false, selectedPacks: [] },
      }),
    );
    await openModelsStep();
    const group = screen.getByRole('radiogroup', { name: 'Download mode' });
    expect(within(group).getByRole('radio', { name: 'Manual' })).toHaveAttribute(
      'aria-checked',
      'true',
    );
    expect(within(group).getByRole('radio', { name: 'Auto' })).toHaveAttribute(
      'aria-checked',
      'false',
    );
  });

  it('keeps a Cancel button for each concurrent pack download', async () => {
    completeSettings();
    setBridge(new MockBridge({ instant: false }));
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await user.click(await screen.findByRole('button', { name: 'Manage packs' }));
    const hinglish = (await screen.findByRole('heading', { name: 'Hinglish' })).closest('section');
    const global = (await screen.findByRole('heading', { name: 'Global' })).closest('section');
    expect(hinglish).not.toBeNull();
    expect(global).not.toBeNull();
    const first = within(hinglish as HTMLElement);
    const second = within(global as HTMLElement);
    await user.click(first.getByRole('button', { name: 'Download' }));
    await user.click(second.getByRole('button', { name: 'Download' }));
    expect(first.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
    expect(second.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
    await user.click(first.getByRole('button', { name: 'Cancel' }));
    await user.click(second.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(first.getByRole('button', { name: 'Download' })).toBeInTheDocument();
      expect(second.getByRole('button', { name: 'Download' })).toBeInTheDocument();
    });
  });

  it('reports a failed verify with the structured reason', async () => {
    completeSettings();
    class DamagedBridge extends MockBridge {
      async verifyPack(): Promise<void> {
        const error = new Error('hash mismatch') as Error & { code: string };
        error.code = 'pack_checksum';
        throw error;
      }
    }
    setBridge(new DamagedBridge({ instant: true }));
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await user.click(await screen.findByRole('button', { name: 'Manage packs' }));
    const hinglish = (await screen.findByRole('heading', { name: 'Hinglish' })).closest('section');
    const card = within(hinglish as HTMLElement);
    await user.click(card.getByRole('button', { name: 'Download' }));
    await card.findByText('Installed');
    await user.click(card.getByRole('button', { name: 'Verify' }));
    expect(await screen.findByText(/missing or damaged.*SHA-256/s)).toBeInTheDocument();
  });
});
