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
    await bridge.transcribe(request, { onProgress: () => undefined });
    expect(invokeMock).toHaveBeenCalledWith('transcribe_file', { request });
    expect(listenMock).toHaveBeenCalledWith('transcribe-progress', expect.any(Function));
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

  it('downloads and imports with the sequence and pack arguments', async () => {
    const bridge = new TauriBridge();
    await bridge.downloadPack('hinglish', { onProgress: () => undefined });
    expect(invokeMock).toHaveBeenCalledWith('download_pack', { id: 'hinglish' });
    expect(listenMock).toHaveBeenCalledWith('pack-progress', expect.any(Function));

    await bridge.importSrt('1\n00:00:01,000 --> 00:00:02,000\nhi\n', 'a.srt', 'en', 'seq-2');
    expect(invokeMock).toHaveBeenCalledWith(
      'import_srt',
      expect.objectContaining({ text: expect.any(String), sequenceId: 'seq-2' }),
    );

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
    const url = await bridge.playbackUrl(
      [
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
      ],
      { startMs: 0, endMs: 1000 },
    );
    expect(url).toMatch(/^asset:\/\/.+preview\.wav\?v=\d+$/);
    expect(invokeMock).toHaveBeenCalledWith('render_playback', expect.any(Object));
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
    invokeMock.mockResolvedValueOnce(`${drive}/data/preview-1.wav` as never);
    const first = await bridge.playbackUrl([], { startMs: 0, endMs: 1000 });
    invokeMock.mockResolvedValueOnce(`${drive}/data/preview-2.wav` as never);
    const second = await bridge.playbackUrl([], { startMs: 0, endMs: 1000 });
    expect(first).not.toBe(second);
    expect(first).toMatch(/\?v=\d+$/);
    expect(second).toMatch(/\?v=\d+$/);
  });
});
