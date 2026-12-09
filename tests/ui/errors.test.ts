import { describe, expect, it } from 'vitest';

import { describeError, ERROR_MESSAGES, errorMessage } from '../../app/ui/src/errors';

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

  it('describes Tauri-shaped objects and plain errors', () => {
    expect(describeError({ code: 'host_timeout', message: 'timed out' })).toContain(
      'did not answer',
    );
    expect(describeError(new Error('plain failure'))).toBe('plain failure');
    expect(describeError('host_busy')).toContain('Another bridge client');
    expect(describeError(null)).toBe('Something went wrong.');
  });
});
