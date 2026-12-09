import { describe, expect, it } from 'vitest';

import { MockBridge } from '../../app/ui/src/bridge';

function request(jobId = 'job-1', sequenceId = 'seq') {
  return {
    audioPath: 'mock://audio.wav',
    language: 'hinglish',
    packId: 'hinglish',
    sequenceId,
    sequenceName: 'Episode',
    jobId,
    createdAt: '2026-12-09T00:00:00Z',
  };
}

describe('Transcription command layer', () => {
  it('cancels a run between stages and stores nothing', async () => {
    const bridge = new MockBridge({ instant: false });
    const progress: number[] = [];
    const run = bridge.transcribe(request(), {
      onProgress: (event) => progress.push(event.percent),
    });
    await bridge.cancelTranscribe('job-1');
    await expect(run).rejects.toThrow('transcribe_cancelled');
    expect(progress.length).toBeGreaterThan(0);
    expect((await bridge.listTranscripts('seq')).transcripts).toHaveLength(0);
  });

  it('stores transcripts per sequence and supports rename, save and delete', async () => {
    const bridge = new MockBridge({ instant: true });
    const outcome = await bridge.transcribe(request(), { onProgress: () => undefined });
    expect(outcome.backend).toBe('cpu');
    expect((await bridge.listTranscripts('seq')).transcripts).toHaveLength(1);
    expect((await bridge.listTranscripts('other')).transcripts).toHaveLength(0);

    const renamed = await bridge.renameTranscript('seq', outcome.transcript.id, 'Renamed');
    expect(renamed.name).toBe('Renamed');

    const edited = { ...outcome.transcript, name: 'Saved from the editor' };
    await bridge.saveTranscript('seq', edited);
    const list = (await bridge.listTranscripts('seq')).transcripts;
    expect(list).toHaveLength(1);
    expect(list[0].name).toBe('Saved from the editor');

    await bridge.deleteTranscript('seq', outcome.transcript.id);
    expect((await bridge.listTranscripts('seq')).transcripts).toHaveLength(0);
    await expect(bridge.openTranscript('seq', 'missing')).rejects.toMatchObject({
      code: 'transcript_missing',
    });
  });
});

