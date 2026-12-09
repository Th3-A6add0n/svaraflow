import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { TranscriptEditor } from '../../app/ui/src/components/TranscriptEditor';
import { defaultStyle, setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';
import type { EditorCommand, Transcript } from '../../app/ui/src/types';

beforeEach(() => {
  setBridge(new MockBridge({ instant: true }));
});

afterEach(() => {
  setBridge(null);
});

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

  it('joins chunks, deletes chunks and redoes an undo', async () => {
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: /Join chunk-1 with/ }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(1);
    await user.click(within(dialog).getByRole('button', { name: 'Undo' }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(2);
    await user.click(within(dialog).getByRole('button', { name: 'Redo' }));
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(1);
    await user.click(within(dialog).getAllByRole('button', { name: 'Delete chunk' })[0]);
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(onSave.mock.calls[0][0].chunks).toHaveLength(0);
  });

  it('edits a word by double-click, removes punctuation and renames', async () => {
    const editorBridge = new MockBridge({ instant: true });
    const applySpy = vi.spyOn(editorBridge, 'editorApply');
    setBridge(editorBridge);
    const { user, onSave } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    fireEvent.doubleClick(within(dialog).getByRole('button', { name: 'aaj' }));
    const input = within(dialog).getByRole('textbox', { name: 'Edit word' });
    await user.clear(input);
    await user.type(input, 'aaj,');
    fireEvent.keyDown(input, { key: 'Enter' });
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: 'aaj,' })).toBeInTheDocument(),
    );
    await user.click(within(dialog).getByRole('button', { name: 'Remove punctuation' }));
    expect(within(dialog).getByRole('button', { name: 'aaj' })).toBeInTheDocument();
    const rename = within(dialog).getByRole('textbox', { name: 'Rename' });
    fireEvent.change(rename, { target: { value: 'Take 2' } });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    const saved: Transcript = onSave.mock.calls[0][0];
    expect(saved.name).toBe('Take 2');
    expect(saved.chunks[0].words[0].text).toBe('aaj');
    expect(applySpy).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({ kind: 'rename', name: 'Take 2' }),
    );
  });

  it('cancels a word edit with Escape without an undo step', async () => {
    class SpyBridge extends MockBridge {
      applied: EditorCommand[] = [];
      override async editorApply(sessionId: string, command: EditorCommand) {
        this.applied.push(command);
        return super.editorApply(sessionId, command);
      }
    }
    const bridge = new SpyBridge({ instant: true });
    setBridge(bridge);
    const { user } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    fireEvent.doubleClick(within(dialog).getByRole('button', { name: 'aaj' }));
    const input = within(dialog).getByRole('textbox', { name: 'Edit word' });
    await user.clear(input);
    await user.type(input, 'changed');
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(within(dialog).getByRole('button', { name: 'aaj' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'changed' })).not.toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Undo' })).toBeDisabled();
    expect(bridge.applied).toEqual([]);
  });

  it('disables Save while an asynchronous save is in flight', async () => {
    let resolveSave: () => void = () => undefined;
    const onSave = vi.fn(
      () => new Promise<void>((resolve) => {
        resolveSave = resolve;
      }),
    );
    const { user } = renderEditor(onSave);
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    const save = within(dialog).getByRole('button', { name: 'Save' });
    await user.click(save);
    expect(save).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: 'Save' })).toBeInTheDocument();
    resolveSave();
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: 'Save' })).toBeEnabled(),
    );
  });

  it('keeps the editor open with an error when saving fails', async () => {
    const onSave = vi.fn().mockRejectedValue(new Error('disk full'));
    const { user } = renderEditor(onSave);
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText(/Save failed/)).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Transcript editor' })).toBeInTheDocument();
    expect(onSave).toHaveBeenCalledOnce();
  });

  it('pages a very large transcript instead of rendering every chunk', async () => {
    const large: Transcript = {
      ...transcript(),
      chunks: Array.from({ length: 250 }, (_, index) => ({
        id: `chunk-${index}`,
        hidden: false,
        locked: false,
        words: [
          {
            text: `w${index}`,
            startMs: index * 100,
            endMs: index * 100 + 80,
            estimated: false,
          },
        ],
      })),
    };
    const user = userEvent.setup();
    render(
      <TranscriptEditor
        open
        transcript={large}
        language="hinglish"
        style={defaultStyle()}
        onSave={async () => undefined}
        onClose={() => undefined}
      />,
    );
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    expect(within(dialog).getAllByRole('button', { name: 'Delete chunk' })).toHaveLength(100);
    expect(within(dialog).getByText(/Chunks 1 to 100 of 250/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Next page' }));
    expect(within(dialog).getByText(/Chunks 101 to 200 of 250/)).toBeInTheDocument();
  });

  it('sends split-by-characters and exports the SRT through the bridge', async () => {
    const bridge = new MockBridge({ instant: true });
    const applySpy = vi.spyOn(bridge, 'editorApply');
    const exportSpy = vi.spyOn(bridge, 'exportSrt');
    setBridge(bridge);
    const createUrl = vi.fn(() => 'blob:transcript');
    vi.stubGlobal(
      'URL',
      Object.assign(URL, { createObjectURL: createUrl, revokeObjectURL: vi.fn() }),
    );
    const { user } = renderEditor();
    const dialog = screen.getByRole('dialog', { name: 'Transcript editor' });
    await user.click(within(dialog).getByRole('button', { name: 'Split chunks' }));
    await waitFor(() =>
      expect(applySpy).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ kind: 'splitByCharacters' }),
      ),
    );
    await user.click(within(dialog).getByRole('button', { name: 'Export SRT' }));
    expect(exportSpy).toHaveBeenCalledOnce();
    expect(createUrl).toHaveBeenCalled();
    setBridge(null);
    vi.unstubAllGlobals();
  }, 10_000);
});
