import { describe, expect, it } from 'vitest';

import {
  absoluteRemovals,
  advancePlayhead,
  marginBands,
  mergeAnalyses,
} from '../../app/ui/src/timeline';
import type { SilenceResult, SilenceSettings } from '../../app/ui/src/types';

const settings: SilenceSettings = {
  thresholdDb: -40,
  auto: true,
  removeLongerThanMs: 500,
  keepTalksLongerThanMs: 100,
  marginBeforeMs: 60,
  marginAfterMs: 80,
  mode: 'remove',
};

function result(remove: [number, number][], savedMs = 0): SilenceResult {
  return {
    keep: [],
    remove: remove.map(([startMs, endMs]) => ({ startMs, endMs })),
    savedMs,
    detectedDb: -40,
    thresholdFallback: false,
    mode: 'remove',
  };
}

describe('timeline helpers', () => {
  it('merges per-range analyses relative to the first range', () => {
    const merged = mergeAnalyses([
      { result: result([[100, 200]], 100), startMs: 5000 },
      { result: result([[50, 150]], 100), startMs: 7000 },
    ]);
    expect(merged.remove).toEqual([
      { startMs: 100, endMs: 200 },
      { startMs: 2050, endMs: 2150 },
    ]);
    expect(merged.savedMs).toBe(200);
  });

  it('draws the left band from marginAfter and the right from marginBefore', () => {
    const bands = marginBands([{ startMs: 400, endMs: 600 }], settings, 1000);
    expect(bands).toEqual([
      { startMs: 320, endMs: 400 },
      { startMs: 600, endMs: 660 },
    ]);
  });

  it('clamps margin bands to the visible range', () => {
    const bands = marginBands([{ startMs: 20, endMs: 990 }], settings, 1000);
    expect(bands[0].startMs).toBe(0);
    expect(bands[1].endMs).toBe(1000);
  });

  it('adds the scope start to removals before the host call', () => {
    expect(absoluteRemovals([{ startMs: 1000, endMs: 2000 }], 5000)).toEqual([
      { startMs: 6000, endMs: 7000 },
    ]);
  });

  it('catches a 50 ms removal inside a 100 ms step at double speed', () => {
    const removals = [{ startMs: 250, endMs: 300 }];
    expect(advancePlayhead(210, 100, removals, 1000)).toBe(300);
    expect(advancePlayhead(300, 100, removals, 1000)).toBe(400);
  });

  it('skips multiple adjacent removals and clamps at the duration', () => {
    const removals = [
      { startMs: 100, endMs: 200 },
      { startMs: 200, endMs: 450 },
    ];
    expect(advancePlayhead(0, 100, removals, 1000)).toBe(450);
    expect(advancePlayhead(200, 100, removals, 1000)).toBe(450);
    expect(advancePlayhead(980, 100, [], 1000)).toBe(1000);
  });
});
