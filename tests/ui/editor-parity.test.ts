import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { describe, expect, it } from 'vitest';

import type { EditorCommand, Transcript } from '../../app/ui/src/types';
import { MockBridge } from './mock-bridge';

interface Fixture {
  transcript: Transcript;
  commands: EditorCommand[];
  expected: {
    chunkIds: string[];
    hidden: boolean[];
    locked: boolean[];
    changed: number[];
    undoLen: number;
    canUndo: boolean;
    canRedo: boolean;
    editedText: string;
  };
}

function fixture(): Fixture {
  return JSON.parse(
    readFileSync(resolve(process.cwd(), '../../tests/fixtures/editor/parity.json'), 'utf8'),
  ) as Fixture;
}

describe('editor test double parity', () => {
  it('matches the shared Rust fixture for counts, flags and undo history', async () => {
    const data = fixture();
    const bridge = new MockBridge({ instant: true });
    let view = await bridge.editorOpen(data.transcript);
    const changed: number[] = [];
    for (const command of data.commands) {
      view = await bridge.editorApply(view.sessionId, command);
      changed.push(view.changed);
    }
    expect(changed).toEqual(data.expected.changed);
    expect(view.transcript.chunks.map((chunk) => chunk.id)).toEqual(data.expected.chunkIds);
    expect(view.transcript.chunks.map((chunk) => chunk.hidden)).toEqual(data.expected.hidden);
    expect(view.transcript.chunks.map((chunk) => chunk.locked)).toEqual(data.expected.locked);
    expect(view.undoLen).toBe(data.expected.undoLen);
    expect(view.canUndo).toBe(data.expected.canUndo);
    expect(view.canRedo).toBe(data.expected.canRedo);
    expect(view.transcript.chunks[1].words[0].text).toBe(data.expected.editedText);
    await bridge.editorClose(view.sessionId);
  });
});
