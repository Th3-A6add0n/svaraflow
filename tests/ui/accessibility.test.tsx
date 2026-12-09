import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import App from '../../app/ui/src/App';
import { setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';

const completedSettings = {
  schemaVersion: 1,
  reduceMotion: false,
  compute: { backend: 'auto' },
  models: { autoDownload: true, selectedPacks: ['hinglish'] },
  updateCheck: true,
  firstRunComplete: true,
  updatePromptDismissed: false,
  acknowledgedUntestedHosts: [],
};

function expectNamedButtons() {
  for (const button of screen.getAllByRole('button')) {
    const name =
      button.getAttribute('aria-label') ??
      button.getAttribute('title') ??
      button.textContent?.trim();
    expect(name, `button ${button.outerHTML.slice(0, 80)}`).toBeTruthy();
  }
}

describe('accessibility guards', () => {
  beforeEach(() => {
    localStorage.clear();
    localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
    localStorage.setItem('svaraflow.packs', JSON.stringify(['hinglish']));
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('gives every button on Home and Settings an accessible name', async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    expectNamedButtons();
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await screen.findByRole('heading', { name: 'Settings' });
    expectNamedButtons();
  });

  it('gives every button in the Silences sections an accessible name', async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    await user.click(screen.getByText('Open Silences'));
    await screen.findByRole('heading', { name: 'Silences · Sections' });
    expectNamedButtons();
  });

  it('gives every button in Captions sections and the packs screen a name', async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    await user.click(screen.getByText('Open Captions'));
    await screen.findByRole('heading', { name: 'Captions · Sections' });
    expectNamedButtons();
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await screen.findByRole('heading', { name: 'Settings' });
    await user.click(screen.getByRole('button', { name: 'Manage packs' }));
    await screen.findByRole('heading', { name: 'Language packs' });
    expectNamedButtons();
  });

  it('keeps the reduced-motion attribute on the document', async () => {
    const user = userEvent.setup();
    render(<App />);
    await screen.findByRole('heading', { name: 'What are we fixing today?' });
    await user.click(screen.getAllByRole('button', { name: 'Settings', exact: true })[0]);
    await user.click(screen.getByRole('switch', { name: 'Reduce motion' }));
    expect(document.documentElement.dataset.reduceMotion).toBe('true');
  });
});
