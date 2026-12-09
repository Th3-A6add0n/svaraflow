import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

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
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await user.click(screen.getByLabelText('Include A1 · Dialogue'));
    await user.click(validate);
    expect(await screen.findByRole('heading', { name: 'Silences · Settings' })).toBeInTheDocument();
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
  });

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
  });
});
