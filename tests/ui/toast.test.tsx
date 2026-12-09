import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { AppProvider, useApp } from '../../app/ui/src/app-context';
import { setBridge } from '../../app/ui/src/bridge';
import { Toast } from '../../app/ui/src/ui';
import { MockBridge } from './mock-bridge';

function Harness() {
  const { notify, toast, dismissToast, setToastPaused } = useApp();
  return (
    <div>
      <button type="button" onClick={() => notify('Saved', 'success')}>
        Show toast
      </button>
      {toast ? (
        <Toast
          kind={toast.kind}
          message={toast.message}
          onClose={dismissToast}
          onPauseChange={setToastPaused}
        />
      ) : null}
    </div>
  );
}

describe('App toast timer', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    vi.useRealTimers();
    setBridge(null);
  });

  it('pauses while hovered and resumes when left', () => {
    render(
      <AppProvider>
        <Harness />
      </AppProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Show toast' }));
    const toast = screen.getByRole('status');
    fireEvent.mouseEnter(toast);
    act(() => vi.advanceTimersByTime(10_000));
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    fireEvent.mouseLeave(toast);
    act(() => vi.advanceTimersByTime(3_900));
    expect(screen.getByRole('status')).toBeInTheDocument();
    act(() => vi.advanceTimersByTime(1_000));
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });

  it('pauses while a control inside the toast has focus', () => {
    render(
      <AppProvider>
        <Harness />
      </AppProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Show toast' }));
    const dismiss = screen.getByRole('button', { name: 'Dismiss notification' });
    act(() => dismiss.focus());
    act(() => vi.advanceTimersByTime(10_000));
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    act(() => dismiss.blur());
    act(() => vi.advanceTimersByTime(4_100));
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});
