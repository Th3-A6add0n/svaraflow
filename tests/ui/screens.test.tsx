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
});
