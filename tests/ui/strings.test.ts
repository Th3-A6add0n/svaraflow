import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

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
  'noTracks',
  'lockedTracks',
  'modelMissing',
  'gpuFallback',
  'guardFired',
  'bridgeLost',
  'backupFailed',
  'diskLow',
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

  it('renders or references every state key from app source', () => {
    const root = resolve(process.cwd(), '../..', 'app/ui/src');
    const sources: string[] = [];
    const walk = (dir: string) => {
      for (const name of readdirSync(dir, { withFileTypes: true })) {
        const path = join(dir, name.name);
        if (name.isDirectory()) walk(path);
        else if (
          (name.name.endsWith('.ts') || name.name.endsWith('.tsx')) &&
          name.name !== 'strings.ts'
        ) {
          sources.push(readFileSync(path, 'utf8'));
        }
      }
    };
    walk(root);
    const all = sources.join('\n');
    for (const key of STATES) {
      expect(
        all.includes(`'${key}'`) || all.includes(`"${key}"`),
        `${key} is declared but never rendered`,
      ).toBe(true);
    }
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
