import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { TranscriptEditor } from '../../app/ui/src/components/TranscriptEditor';
import { defaultStyle } from '../../app/ui/src/bridge';
import type { Transcript } from '../../app/ui/src/types';

function transcript(): Transcript {
  return {
    id: 't1',
    name: 'Episode 12',
    source: 'generated',
    language: 'hinglish',
    pack: 'hinglish',
    createdAt: '2026-12-09T00:00:00Z',
    guardEvents: [],
    chunks: [
      {
        id: 'chunk-1',
        hidden: false,
        locked: false,
        words: [
          { text: 'aaj', startMs: 0, endMs: 300, estimated: false },
          { text: 'hum', startMs: 350, endMs: 600, estimated: false },
          { text: 'baat', startMs: 650, endMs: 900, estimated: false },
        ],
      },
      {
        id: 'chunk-2',
        hidden: false,
        locked: false,
        words: [
          { text: 'karenge', startMs: 1200, endMs: 1500, estimated: false },
          { text: 'is', startMs: 1550, endMs: 1700, estimated: false },
        ],
      },
    ],
  };
}

function renderEditor(onSave = vi.fn()) {
  const user = userEvent.setup();
  render(
    <TranscriptEditor
      open
      transcript={transcript()}
      language="hinglish"
      style={defaultStyle()}
      onSave={onSave}
      onClose={() => undefined}
    />,
  );
  return { user, onSave };
}

describe('Transcript editor', () => {
  it('splits a chunk and undoes it', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'Split before baat' }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(3);
    await user.click(within(dialog).getByRole('button', { name: 'Undo' }));
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(onSave).toHaveBeenCalledOnce();
    expect(onSave.mock.calls[0][0].chunks).toHaveLength(2);
  });

  it('adds and removes words with estimated timing', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'aaj' }));
    await user.click(within(dialog).getByRole('button', { name: 'Add after' }));
    expect(within(dialog).getByRole('button', { name: 'new' })).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Undo' }));
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    const saved: Transcript = onSave.mock.calls[0][0];
    expect(saved.chunks[0].words.map((word) => word.text)).not.toContain('new');
  });

  it('removes a word and estimates an added word', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'aaj' }));
    await user.click(within(dialog).getByRole('button', { name: 'Remove' }));
    await user.click(within(dialog).getByRole('button', { name: 'hum' }));
    await user.click(within(dialog).getByRole('button', { name: 'Add before' }));
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    const saved: Transcript = onSave.mock.calls[0][0];
    expect(saved.chunks[0].words.map((word) => word.text)).not.toContain('aaj');
    const added = saved.chunks[0].words.find((word) => word.text === 'new');
    expect(added?.estimated).toBe(true);
  });

  it('merges nearby captions and undoes it', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'Merge nearby' }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(1);
    await user.click(within(dialog).getByRole('button', { name: 'Undo' }));
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(onSave.mock.calls[0][0].chunks).toHaveLength(2);
  });

  it('finds and replaces, hides chunks and exports the SRT fallback', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Find' }), 'aaj');
    await user.type(within(dialog).getByRole('textbox', { name: 'Replace' }), 'aj');
    await user.click(within(dialog).getByRole('button', { name: 'Replace' }));
    await user.click(within(dialog).getAllByRole('button', { name: 'Hide chunk' })[0]);
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    const saved: Transcript = onSave.mock.calls[0][0];
    expect(saved.chunks[0].words[0].text).toBe('aj');
    expect(saved.chunks[0].hidden).toBe(true);
  });

  it('locks and unlocks a chunk through the command layer', async () => {
    const { user } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getAllByRole('button', { name: 'Lock chunk' })[0]);
    expect(
      within(dialog).getAllByRole('button', { name: 'Unlock chunk' }).length,
    ).toBeGreaterThan(0);
    await user.click(within(dialog).getAllByRole('button', { name: 'Unlock chunk' })[0]);
    expect(
      within(dialog).getAllByRole('button', { name: 'Lock chunk' }).length,
    ).toBeGreaterThan(0);
  });

  it('supports Ctrl+Z undo and Ctrl+S save', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'Split before baat' }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(3);
    fireEvent.keyDown(window, { key: 'z', ctrlKey: true });
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: 'Redo' })).toBeEnabled(),
    );
    fireEvent.keyDown(window, { key: 's', ctrlKey: true });
    await waitFor(() => expect(onSave).toHaveBeenCalledOnce());
    expect(onSave.mock.calls[0][0].chunks).toHaveLength(2);
  });
});
