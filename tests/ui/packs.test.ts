import { describe, expect, it } from 'vitest';

import { MockBridge } from '../../app/ui/src/bridge';

describe('Pack command layer', () => {
  it('uses the shipped catalog for the wizard and the packs screen', async () => {
    const bridge = new MockBridge({ instant: true });
    const packs = await bridge.listPacks();
    expect(packs.map((pack) => pack.id)).toEqual(['hinglish', 'global', 'silero-v6']);
    for (const pack of packs) {
      for (const file of pack.files) {
        expect(file.url).toMatch(/^https:\/\//);
        expect(file.sha256).toHaveLength(64);
        expect(file.size).toBeGreaterThan(0);
      }
    }
    const hinglish = packs.find((pack) => pack.id === 'hinglish');
    expect(hinglish?.files[0].url).toContain('AUTHOR_HF_REPO');
  });

  it('cancels an in-flight download and leaves the pack missing', async () => {
    const bridge = new MockBridge({ instant: false });
    const progress: number[] = [];
    const download = bridge.downloadPack('hinglish', {
      onProgress: (event) => progress.push(event.percent),
    });
    await bridge.cancelPack('hinglish');
    await expect(download).rejects.toThrow('download_cancelled');
    expect(progress.length).toBeGreaterThan(0);
    const states = await bridge.installedPacks();
    expect(states.find((state) => state.id === 'hinglish')?.state).toBe('missing');
  });
});
