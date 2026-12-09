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

async function openSettings() {
  localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole('heading', { name: 'What are we fixing today?' });
  await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
  await screen.findByRole('heading', { name: 'Settings' });
  return user;
}

describe('Settings screen', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('exports and re-imports user presets through the bridge without duplicates', async () => {
    const bridge = new MockBridge({ instant: true });
    setBridge(bridge);
    await bridge.presetUserSave('silence', {
      kind: 'silence',
      schemaVersion: 1,
      presets: [
        {
          id: 'mine',
          name: 'Mine',
          builtin: false,
          schemaVersion: 1,
          value: {
            removeLongerThanMs: 400,
            keepTalksLongerThanMs: 100,
            marginBeforeMs: 60,
            marginAfterMs: 80,
          },
        },
      ],
    });
    const blobs: Blob[] = [];
    vi.stubGlobal(
      'URL',
      Object.assign(URL, {
        createObjectURL: (blob: Blob) => {
          blobs.push(blob);
          return 'blob:presets';
        },
        revokeObjectURL: () => undefined,
      }),
    );
    const user = await openSettings();
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => undefined);
    await user.click(screen.getByRole('button', { name: 'Export all presets' }));
    await waitFor(() => expect(blobs).toHaveLength(1));
    const text = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(blobs[0]);
    });
    expect(JSON.parse(text)).toEqual(
      expect.objectContaining({
        silence: expect.objectContaining({
          kind: 'silence',
          presets: [expect.objectContaining({ id: 'mine', builtin: false })],
        }),
      }),
    );
    const file = new File([text], 'presets.json', { type: 'application/json' });
    await user.upload(screen.getByLabelText('Import preset bundle'), file);
    await waitFor(async () => {
      const saved = await bridge.presetUserLoad('silence');
      expect(saved.presets.filter((preset) => preset.id === 'mine')).toHaveLength(1);
    });
    vi.unstubAllGlobals();
  }, 15_000);

  it('saves the backend, threads and reduce-motion preference', async () => {
    const user = await openSettings();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Backend' }), 'cpu');
    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem('svaraflow.settings') ?? '{}');
      expect(stored.compute.backend).toBe('cpu');
    });
    const threads = screen.getByRole('spinbutton', { name: 'Threads' });
    await user.clear(threads);
    await user.type(threads, '8');
    await user.tab();
    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem('svaraflow.settings') ?? '{}');
      expect(stored.compute.threads).toBe(8);
    });
    await user.click(screen.getByRole('switch', { name: 'Reduce motion' }));
    await waitFor(() => {
      expect(document.documentElement.dataset.reduceMotion).toBe('true');
    });
  });

  it('shows the about panel, licences and resets settings', async () => {
    const user = await openSettings();
    await user.click(screen.getByRole('button', { name: 'Open-source licences' }));
    expect(await screen.findByRole('dialog', { name: 'Open-source licences' })).toBeInTheDocument();
    expect(screen.getByText(/Lucide icons/)).toBeInTheDocument();
    await user.click(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Close', exact: true }),
    );
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    await user.click(screen.getByRole('button', { name: 'Reset settings' }));
    await waitFor(() => {
      const stored = JSON.parse(localStorage.getItem('svaraflow.settings') ?? '{}');
      expect(stored.compute.backend).toBe('auto');
      expect(stored.firstRunComplete).toBe(false);
    });
  });
});
