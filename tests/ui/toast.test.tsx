import { act, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { AppProvider, useApp } from '../../app/ui/src/app-context';

function Harness() {
  const { notify, toast, dismissToast, setToastPaused } = useApp();
  return (
    <div>
      <button type="button" onClick={() => notify('Saved', 'success')}>
        Show toast
      </button>
      {toast ? (
        <div
          role="status"
          onMouseEnter={() => setToastPaused(true)}
          onMouseLeave={() => setToastPaused(false)}
          onFocus={() => setToastPaused(true)}
          onBlur={() => setToastPaused(false)}
        >
          {toast.message}
          <button type="button" onClick={dismissToast}>
            Dismiss
          </button>
        </div>
      ) : null}
    </div>
  );
}

describe('App toast timer', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('pauses while hovered or focused and resumes when left', () => {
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
});
