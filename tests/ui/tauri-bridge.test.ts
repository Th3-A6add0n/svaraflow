import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  isTauri: () => true,
  convertFileSrc: (path: string) => `asset://${path}`,
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => undefined),
}));

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

import { defaultStyle, TauriBridge } from '../../app/ui/src/bridge';
import type { EditorCommand } from '../../app/ui/src/types';

const invokeMock = vi.mocked(invoke);
const listenMock = vi.mocked(listen);

describe('Tauri command names and arguments', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockReset();
    invokeMock.mockResolvedValue({} as never);
    listenMock.mockResolvedValue(() => undefined);
  });

  it('transcribes with the request object and filters progress by job id', async () => {
    const bridge = new TauriBridge();
    const request = {
      audioPath: 'a.wav',
      language: 'hinglish',
      packId: 'hinglish',
      sequenceId: 'seq',
      sequenceName: 'Episode',
      jobId: 'job-7',
      createdAt: '2026-12-09T00:00:00Z',
    };
    let listener: ((event: { payload: { jobId: string; stage: string; percent: number } }) => void) | undefined;
    const unlisten = vi.fn();
    listenMock.mockImplementationOnce(async (_name, callback) => {
      listener = callback as typeof listener;
      return unlisten;
    });
    const onProgress = vi.fn();
    invokeMock.mockImplementationOnce(async () => {
      listener?.({ payload: { jobId: '', stage: 'setup', percent: 2 } });
      listener?.({ payload: { jobId: 'other', stage: 'decoding', percent: 10 } });
      listener?.({ payload: { jobId: 'job-7', stage: 'decoding', percent: 40 } });
      return { transcript: {}, backend: 'cpu' } as never;
    });
    await bridge.transcribe(request, { onProgress });
    expect(invokeMock).toHaveBeenCalledWith('transcribe_file', { request });
    expect(listenMock).toHaveBeenCalledWith('transcribe-progress', expect.any(Function));
    expect(onProgress).toHaveBeenCalledTimes(1);
    expect(onProgress).toHaveBeenCalledWith(
      expect.objectContaining({ jobId: 'job-7', percent: 40 }),
    );
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('sends editor commands with sessionId and camelCase tags', async () => {
    const bridge = new TauriBridge();
    await bridge.editorApply('editor-1', {
      kind: 'split',
      chunkId: 'c1',
      wordIndex: 1,
    });
    expect(invokeMock).toHaveBeenCalledWith('editor_apply', {
      sessionId: 'editor-1',
      command: { kind: 'split', chunkId: 'c1', wordIndex: 1 },
    });
  });

  it('unlistens when a command rejects', async () => {
    const bridge = new TauriBridge();
    const unlisten = vi.fn();
    listenMock.mockResolvedValue(() => unlisten());
    invokeMock.mockRejectedValueOnce(new Error('offline') as never);
    await expect(
      bridge.downloadPack('hinglish', { onProgress: () => undefined }),
    ).rejects.toThrow('offline');
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('unlistens when a transcription rejects', async () => {
    const bridge = new TauriBridge();
    const unlisten = vi.fn();
    listenMock.mockResolvedValue(() => unlisten());
    invokeMock.mockRejectedValueOnce(new Error('offline') as never);
    await expect(
      bridge.transcribe(
        {
          audioPath: 'a.wav',
          language: 'hinglish',
          packId: 'hinglish',
          sequenceId: 'seq',
          sequenceName: 'Episode',
          jobId: 'job-8',
          createdAt: '2026-12-09T00:00:00Z',
        },
        { onProgress: () => undefined },
      ),
    ).rejects.toThrow('offline');
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('sends all fifteen editor variants on the wire', async () => {
    const bridge = new TauriBridge();
    const commands: EditorCommand[] = [
      { kind: 'split', chunkId: 'c1', wordIndex: 1 },
      { kind: 'join', leftId: 'c1', rightId: 'c2' },
      { kind: 'addWord', chunkId: 'c1', index: 1, text: 'new' },
      { kind: 'removeWord', chunkId: 'c1', index: 1 },
      { kind: 'editWord', chunkId: 'c1', index: 0, text: 'changed' },
      { kind: 'findReplace', query: 'a', replacement: 'b', matchCase: false },
      { kind: 'removePunctuation' },
      { kind: 'splitByCharacters', characters: '. , ?' },
      { kind: 'mergeNearby', gapMs: 400 },
      { kind: 'setHidden', chunkId: 'c1', hidden: true },
      { kind: 'setLocked', chunkId: 'c1', locked: true },
      { kind: 'deleteChunk', chunkId: 'c1' },
      { kind: 'rename', name: 'Take 2' },
      { kind: 'undo' },
      { kind: 'redo' },
    ];
    for (const command of commands) {
      await bridge.editorApply('editor-1', command);
      expect(invokeMock).toHaveBeenLastCalledWith('editor_apply', {
        sessionId: 'editor-1',
        command,
      });
    }
  });

  it('downloads and imports with the sequence and pack arguments', async () => {
    const bridge = new TauriBridge();
    let listener: ((event: { payload: { packId: string; stage: string; percent: number } }) => void) | undefined;
    const unlisten = vi.fn();
    listenMock.mockImplementationOnce(async (_name, callback) => {
      listener = callback as typeof listener;
      return unlisten;
    });
    const onProgress = vi.fn();
    invokeMock.mockImplementationOnce(async () => {
      listener?.({ payload: { packId: '', stage: 'downloading', percent: 1 } });
      listener?.({ payload: { packId: 'global', stage: 'downloading', percent: 5 } });
      listener?.({ payload: { packId: 'hinglish', stage: 'downloading', percent: 55 } });
      return { id: 'hinglish', state: 'installed', bytes: 1, totalBytes: 1 } as never;
    });
    await bridge.downloadPack('hinglish', { onProgress });
    expect(invokeMock).toHaveBeenCalledWith('download_pack', { id: 'hinglish' });
    expect(listenMock).toHaveBeenCalledWith('pack-progress', expect.any(Function));
    expect(onProgress).toHaveBeenCalledTimes(1);
    expect(onProgress).toHaveBeenCalledWith(
      expect.objectContaining({ packId: 'hinglish', percent: 55 }),
    );
    expect(unlisten).toHaveBeenCalledOnce();

    await bridge.importSrt('1\n00:00:01,000 --> 00:00:02,000\nhi\n', 'a.srt', 'en', 'seq-2');
    expect(invokeMock).toHaveBeenCalledWith('import_srt', {
      text: '1\n00:00:01,000 --> 00:00:02,000\nhi\n',
      id: expect.stringMatching(/^srt-\d+$/),
      name: 'a.srt',
      language: 'en',
      createdAt: expect.stringMatching(/Z$/),
      sequenceId: 'seq-2',
    });

    await bridge.presetUserSave('silence', { kind: 'silence', schemaVersion: 1, presets: [] });
    expect(invokeMock).toHaveBeenCalledWith('preset_user_save', {
      kind: 'silence',
      bundle: { kind: 'silence', schemaVersion: 1, presets: [] },
    });
  });

  it('renders playback and converts the returned path to an asset URL', async () => {
    const drive = String.fromCharCode(67) + ':';
    const bridge = new TauriBridge();
    invokeMock.mockResolvedValueOnce(`${drive}/data/preview.wav` as never);
    const clips = [
      {
        id: 'c1',
        path: `${drive}/media/a.wav`,
        srcInMs: 0,
        srcOutMs: 1000,
        timelineStartMs: 0,
        speed: 1,
        enabled: true,
        gainDb: 0,
      },
    ];
    const range = { startMs: 0, endMs: 1000 };
    const url = await bridge.playbackUrl(clips, range);
    expect(url).toMatch(/^asset:\/\/.+preview\.wav\?v=\d+$/);
    expect(invokeMock).toHaveBeenCalledWith('render_playback', { clips, range });
  });

  it('maps caption display times and style onto the host plan', async () => {
    const bridge = new TauriBridge();
    const style = defaultStyle();
    await bridge.captionsApply({
      sequenceId: 'seq-1',
      style,
      chunks: [
        {
          id: 'c1',
          hidden: false,
          locked: false,
          displayStartMs: 1250,
          displayEndMs: 2400,
          words: [
            { text: 'hello', startMs: 1300, endMs: 1700, estimated: false },
            { text: 'world', startMs: 1800, endMs: 2400, estimated: false },
          ],
        },
      ],
    });
    expect(invokeMock).toHaveBeenCalledWith('captions_apply', {
      plan: {
        sequenceId: 'seq-1',
        chunks: [
          {
            id: 'c1',
            words: [
              { text: 'hello', startMs: 1300, endMs: 1700 },
              { text: 'world', startMs: 1800, endMs: 2400 },
            ],
            lines: undefined,
            startMs: 1250,
            endMs: 2400,
            style,
          },
        ],
      },
    });
  });

  it('returns a new asset URL for each render so a stale file cannot be cached', async () => {
    const drive = String.fromCharCode(67) + ':';
    const bridge = new TauriBridge();
    invokeMock.mockResolvedValue(`${drive}/data/preview.wav` as never);
    const now = vi.spyOn(Date, 'now').mockReturnValueOnce(1_000).mockReturnValueOnce(2_000);
    const first = await bridge.playbackUrl([], { startMs: 0, endMs: 1000 });
    const second = await bridge.playbackUrl([], { startMs: 0, endMs: 1000 });
    now.mockRestore();
    expect(first).not.toBe(second);
    expect(first).toContain('preview.wav?v=1000');
    expect(second).toContain('preview.wav?v=2000');
    expect(first).toMatch(/\?v=\d+$/);
    expect(second).toMatch(/\?v=\d+$/);
  });
});
