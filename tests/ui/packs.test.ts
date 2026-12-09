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
    const apex = hinglish?.files[0];
    expect(apex?.sha256).toBe(
      'bef6d9d571e9e7bd3cd2ebba8b2d5c9cc4731e210d6750ae6a9c621a87e60d4c',
    );
    expect(apex?.size).toBe(874_188_075);
    if (apex?.url.includes('AUTHOR_HF_REPO')) {
      expect(apex.url).toBe(
        'https://huggingface.co/AUTHOR_HF_REPO/resolve/main/ggml-hinglish-apex-q8_0.bin',
      );
    } else {
      // A future author-hosted URL must serve the exact file; the public
      // Marquestra mirror is third-party and is not accepted here.
      expect(apex?.url).toMatch(
        /^https:\/\/huggingface\.co\/[^/]+\/[^/]+\/resolve\/main\/ggml-hinglish-apex-q8_0\.bin$/,
      );
      expect(apex?.url.toLowerCase()).not.toContain('marquestra');
    }
    const otherPlaceholders = packs
      .filter((pack) => pack.id !== 'hinglish')
      .flatMap((pack) => pack.files)
      .filter((file) => file.url.includes('AUTHOR_HF_REPO'));
    expect(otherPlaceholders).toEqual([]);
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
