import { readFileSync, readdirSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

import { describe, expect, it } from 'vitest';

const ROOT = resolve(process.cwd(), '../..');
const SRC = join(ROOT, 'app/ui/src');

function files(dir: string): string[] {
  const result: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) result.push(...files(path));
    else if (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx')) result.push(path);
  }
  return result;
}

describe('rule 15: no mock implementation in the product UI', () => {
  it('keeps every mock editor, flow, silence, SRT and preset algorithm in tests', () => {
    const banned = [
      'class MockBridge',
      'MOCK_PACKS',
      'mockTranscript',
      'mockFlow',
      'mockAnalyze',
      'mockDbFrames',
      'MockEditorSession',
      'MOCK_DURATION_MS',
      'function mockView',
      'function mockEditorCommand',
    ];
    const offenders: string[] = [];
    for (const path of files(SRC)) {
      const source = readFileSync(path, 'utf8');
      for (const marker of banned) {
        if (source.includes(marker)) {
          offenders.push(`${relative(ROOT, path)} contains ${marker}`);
        }
      }
    }
    expect(offenders, offenders.join('\n')).toEqual([]);
    const imports = files(SRC).filter((path) =>
      /from ['"][^'"]*tests\//.test(readFileSync(path, 'utf8')),
    );
    expect(imports).toEqual([]);
    const storage = files(SRC).filter((path) =>
      readFileSync(path, 'utf8').includes('localStorage'),
    );
    expect(storage).toEqual([]);
  });

  it('never names the test double in the product UI', () => {
    const mentions: string[] = [];
    for (const path of files(SRC)) {
      const source = readFileSync(path, 'utf8');
      if (source.includes('MockBridge')) mentions.push(relative(ROOT, path));
    }
    expect(mentions).toEqual([]);
  });
});
