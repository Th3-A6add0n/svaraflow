import { describe, expect, it } from 'vitest';

import {
  HOST_STATUS_KIND,
  HOST_STATUS_LABEL,
  STATE_COPY,
  hostDifference,
  stateCopy,
} from '../../app/ui/src/strings';
import type { HostStatus } from '../../app/ui/src/types';

const STATUSES: HostStatus[] = ['ready', 'needsSetup', 'untested', 'unsupported'];
const STATES = [
  'noHost',
  'noSequence',
  'emptyScope',
  'lockedTracks',
  'modelMissing',
  'gpuFallback',
  'guardFired',
  'bridgeLost',
  'backupFailed',
  'diskLow',
  'updateAvailable',
] as const;

describe('state and host copy', () => {
  it('covers every state from the UX state table', () => {
    expect(Object.keys(STATE_COPY).sort()).toEqual([...STATES].sort());
    for (const key of STATES) {
      expect(stateCopy(key).length).toBeGreaterThan(20);
    }
    expect(stateCopy('noSequence')).toMatch(/Open a sequence/);
    expect(stateCopy('gpuFallback')).toMatch(/CPU/);
    expect(stateCopy('bridgeLost')).toMatch(/restore the backup/i);
  });

  it('labels every host status and explains the differences', () => {
    for (const status of STATUSES) {
      expect(HOST_STATUS_LABEL[status].length).toBeGreaterThan(3);
      expect(HOST_STATUS_KIND[status]).toMatch(/success|warning|error|neutral/);
    }
    expect(hostDifference('premiere')).toMatch(/in place/);
    expect(hostDifference('resolve')).toMatch(/new timeline/);
    expect(hostDifference('demo')).toMatch(/Demo host/);
    expect(hostDifference(undefined)).toMatch(/Connect a host/);
  });
});
