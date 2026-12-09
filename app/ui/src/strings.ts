/**
 * User-facing copy kept in one place so the screens hold no strings that a
 * later localisation pass would have to find again. Error codes live in
 * `errors.ts`; this module covers state banners, host labels and differences.
 */

import type { HostStatus } from './types';

export const APP_NAME = 'SvaraFlow';

export const HOST_STATUS_LABEL: Record<HostStatus, string> = {
  ready: 'Ready',
  needsSetup: 'Needs setup',
  untested: 'Untested',
  unsupported: 'Unsupported',
};

export const HOST_STATUS_KIND: Record<HostStatus, 'success' | 'warning' | 'error' | 'neutral'> = {
  ready: 'success',
  needsSetup: 'warning',
  untested: 'warning',
  unsupported: 'error',
};

export type StateKey =
  | 'noHost'
  | 'noSequence'
  | 'emptyScope'
  | 'lockedTracks'
  | 'modelMissing'
  | 'gpuFallback'
  | 'guardFired'
  | 'bridgeLost'
  | 'backupFailed'
  | 'diskLow'
  | 'updateAvailable';

export const STATE_COPY: Record<StateKey, string> = {
  noHost:
    'Open Premiere Pro or DaVinci Resolve, load a sequence and keep the host panel open.',
  noSequence:
    'Open a sequence in the host, then re-check. The tools stay open but actions are disabled until a sequence exists.',
  emptyScope:
    'Choose a scope and at least one audio track; the action stays disabled until the selection is usable.',
  lockedTracks:
    'A selected track is locked. Analysis still runs; the host decides whether the cut is applied.',
  modelMissing:
    'Download the missing language pack or speech detector before starting the run.',
  gpuFallback:
    'The GPU backend was unavailable or ran out of memory. The run continues on the CPU with a longer ETA.',
  guardFired:
    'The loop guard re-decoded one or more windows. No action is needed; the guard details show what happened.',
  bridgeLost:
    'The host bridge disconnected mid-run. The run stops; restore the backup from the finish dialog or run history.',
  backupFailed:
    'The backup could not be created, so the run is blocked. Check the host bin and the project permissions, then try again.',
  diskLow:
    'Disk space is low. Free space before downloading a model or rendering a preview.',
  updateAvailable:
    'A newer SvaraFlow release is available. Open the release notes when you are ready; nothing installs silently.',
};

/** One host-specific sentence for the sections screens. */
export function hostDifference(hostId: string | undefined): string {
  switch (hostId) {
    case 'premiere':
      return 'Premiere edits the sequence in place and keeps a backup in the SvaraFlow/Backups bin.';
    case 'resolve':
      return 'Resolve builds a new timeline from XML, renames the original to a backup and gives the new timeline the original name.';
    case 'demo':
      return 'Demo host: a local audio file stands in for the timeline. Nothing is written to a real project.';
    default:
      return 'Connect a host to see which edits are in place and which build a new timeline.';
  }
}

export function stateCopy(key: StateKey): string {
  return STATE_COPY[key];
}
