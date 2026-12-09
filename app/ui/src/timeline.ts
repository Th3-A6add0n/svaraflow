//! Pure timeline helpers for the Silences screen.
//!
//! These functions only translate between timeline coordinates and the model
//! the Rust core returns; detection itself stays in `core-audio`.

import type { Range, SilenceResult, SilenceSettings } from './types';

/** One analysis result for one scope range, relative to that range. */
export interface AnalysisPart {
  result: SilenceResult;
  startMs: number;
}

/** Merge per-range results into one result relative to the first range. */
export function mergeAnalyses(parts: AnalysisPart[]): SilenceResult {
  if (parts.length === 0) {
    return {
      keep: [],
      remove: [],
      savedMs: 0,
      detectedDb: -119,
      thresholdFallback: false,
      mode: 'remove',
    };
  }
  const base = parts[0].startMs;
  const shift = (range: Range, startMs: number): Range => ({
    startMs: range.startMs + startMs - base,
    endMs: range.endMs + startMs - base,
  });
  const keep = parts
    .flatMap((part) => part.result.keep.map((range) => shift(range, part.startMs)))
    .filter((range) => range.endMs > range.startMs);
  const remove = parts
    .flatMap((part) => part.result.remove.map((range) => shift(range, part.startMs)))
    .filter((range) => range.endMs > range.startMs);
  return {
    keep,
    remove,
    savedMs: parts.reduce((total, part) => total + part.result.savedMs, 0),
    detectedDb: parts[0].result.detectedDb,
    thresholdFallback: parts.some((part) => part.result.thresholdFallback),
    mode: 'remove',
  };
}

/** Green margin bands around each removal, in the same relative coordinates. */
export function marginBands(
  remove: Range[],
  settings: SilenceSettings,
  durationMs: number,
): Range[] {
  return remove.flatMap((range) => {
    const bands: Range[] = [];
    const left = Math.max(0, range.startMs - settings.marginAfterMs);
    if (left < range.startMs) {
      bands.push({ startMs: left, endMs: range.startMs });
    }
    const right = Math.min(durationMs, range.endMs + settings.marginBeforeMs);
    if (right > range.endMs) {
      bands.push({ startMs: range.endMs, endMs: right });
    }
    return bands;
  });
}

/** Convert analysis-relative removals to absolute timeline ranges for the host. */
export function absoluteRemovals(remove: Range[], baseStartMs: number): Range[] {
  return remove.map((range) => ({
    startMs: range.startMs + baseStartMs,
    endMs: range.endMs + baseStartMs,
  }));
}

/** Resolve the draft language after auto-detection. */
export function resolvedLanguage(requested: string, transcriptLanguage: string): string {
  if (requested === 'auto') {
    return transcriptLanguage.trim() || 'auto';
  }
  return requested;
}

/** Number of distinct windows the guard actually re-decoded (not initial). */
export function guardRetryCount(
  events: { action: string; windowStartMs: number }[],
): number {
  return new Set(
    events
      .filter((event) => event.action !== 'initial')
      .map((event) => event.windowStartMs),
  ).size;
}

/**
 * Advance the playhead by `stepMs` while skipping whole removal intervals.
 *
 * The step is the distance covered between two ticks (50 ms times the playback
 * speed). Checking the interval, not only the start point, catches a short
 * removal that falls between two ticks at a fast speed.
 */
export function advancePlayhead(
  positionMs: number,
  stepMs: number,
  removals: Range[],
  durationMs: number,
): number {
  const limit = Math.max(0, durationMs);
  let next = Math.min(limit, positionMs + Math.max(0, stepMs));
  for (const removal of removals) {
    if (removal.endMs <= positionMs || removal.startMs > next) continue;
    next = Math.min(limit, Math.max(positionMs, removal.endMs));
  }
  return next;
}
