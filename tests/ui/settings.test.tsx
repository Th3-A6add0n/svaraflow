import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import App from '../../app/ui/src/App';
import { MockBridge, setBridge } from '../../app/ui/src/bridge';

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
