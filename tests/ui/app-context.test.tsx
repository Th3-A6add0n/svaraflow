import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';

import { AppProvider, useApp } from '../../app/ui/src/app-context';
import { setBridge } from '../../app/ui/src/bridge';
import type { HostConnection } from '../../app/ui/src/types';
import { MockBridge } from './mock-bridge';

function Harness() {
  const {
    sequence,
    refreshHosts,
    silenceSelection,
    setSilenceSelection,
    captionDraft,
    setCaptionDraft,
  } = useApp();
  return (
    <div>
      <span data-testid="sequence">{sequence?.name ?? 'none'}</span>
      <span data-testid="selection">{silenceSelection ? 'set' : 'none'}</span>
      <span data-testid="draft">{captionDraft ? 'set' : 'none'}</span>
      <button
        type="button"
        onClick={() => {
          setSilenceSelection({ scope: 'entire', trackIds: [], trackModes: [], ranges: [] });
          setCaptionDraft({ transcript: null, language: 'hinglish', packId: 'hinglish' });
        }}
      >
        Draft
      </button>
      <button type="button" onClick={() => void refreshHosts()}>
        Refresh hosts
      </button>
    </div>
  );
}

describe('host connection state', () => {
  it('clears the sequence when the bridge disconnects', async () => {
    class ToggleBridge extends MockBridge {
      connected = true;

      override async hostConnection(): Promise<HostConnection> {
        if (!this.connected) return { connected: false, host: null };
        return super.hostConnection();
      }
    }
    const bridge = new ToggleBridge({ instant: true });
    setBridge(bridge);
    const user = userEvent.setup();
    render(
      <AppProvider>
        <Harness />
      </AppProvider>,
    );
    await waitFor(() =>
      expect(screen.getByTestId('sequence')).toHaveTextContent('Podcast episode 12'),
    );
    await user.click(screen.getByRole('button', { name: 'Draft' }));
    expect(screen.getByTestId('selection')).toHaveTextContent('set');
    expect(screen.getByTestId('draft')).toHaveTextContent('set');
    bridge.connected = false;
    await user.click(screen.getByRole('button', { name: 'Refresh hosts' }));
    await waitFor(() => expect(screen.getByTestId('sequence')).toHaveTextContent('none'));
    expect(screen.getByTestId('selection')).toHaveTextContent('none');
    expect(screen.getByTestId('draft')).toHaveTextContent('none');
    setBridge(null);
  });
});
