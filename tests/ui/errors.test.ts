import { readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';

import { describe, expect, it } from 'vitest';

import { describeError, ERROR_MESSAGES, errorMessage } from '../../app/ui/src/errors';

const ROOT = resolve(process.cwd(), '../..');

describe('bridge error messages', () => {
  it('maps every known code to a sentence without placeholders', () => {
    expect(Object.keys(ERROR_MESSAGES).length).toBeGreaterThanOrEqual(29);
    for (const [code, message] of Object.entries(ERROR_MESSAGES)) {
      expect(message.length, code).toBeGreaterThan(10);
      expect(message, code).not.toContain('undefined');
      expect(message, code).not.toContain('{{');
    }
  });

  it('falls back to the supplied message for an unknown code', () => {
    expect(errorMessage('new_code', 'A new message')).toBe('A new message');
    expect(errorMessage('new_code')).toContain('new_code');
  });

  it('maps every Rust error code and never leaks a path', () => {
    const codes = new Set<string>();
    for (const name of readdirSync(join(ROOT, 'app/src-tauri/src'))) {
      if (!name.endsWith('.rs')) continue;
      const source = readFileSync(join(ROOT, 'app/src-tauri/src', name), 'utf8');
      for (const match of source.matchAll(/AppError::new\(\s*"([a-z0-9_]+)"/g)) {
        codes.add(match[1]);
      }
    }
    expect(codes.size).toBeGreaterThan(30);
    for (const code of codes) {
      expect(ERROR_MESSAGES[code], `missing UI message for ${code}`).toBeTruthy();
    }
    for (const [code, message] of Object.entries(ERROR_MESSAGES)) {
      expect(message, code).not.toMatch(/(^|[^A-Za-z])[A-Za-z]:[\\/]/);
      expect(message, code).not.toMatch(/\/(Users|home|tmp)\//);
      expect(message, code).not.toMatch(/svara-data/i);
    }
  });

  it('describes Tauri-shaped objects and plain errors', () => {
    expect(describeError({ code: 'host_timeout', message: 'timed out' })).toContain(
      'did not answer',
    );
    expect(
      describeError({ code: 'srt_invalid', message: 'the parser stopped at line 7' }),
    ).toContain('line 7');
    expect(describeError(new Error('plain failure'))).toBe('plain failure');
    expect(describeError('host_busy')).toContain('Another bridge client');
    expect(describeError(null)).toBe('Something went wrong.');
  });
});
