import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  assertThemeContrast,
  contrastRatio,
  contrastViolations,
  type Tokens,
} from './theme-guard';

const tokensPath = fileURLToPath(
  new URL('../../app/ui/src/tokens.json', import.meta.url),
);
const tokens = JSON.parse(readFileSync(tokensPath, 'utf8')) as Tokens;

describe('ThemeGuard', () => {
  it('passes every text-on-background pair in the design system', () => {
    expect(tokens.contrast).toHaveLength(11);
    expect(contrastViolations(tokens)).toEqual([]);
    expect(() => assertThemeContrast(tokens)).not.toThrow();
  });

  it('computes the WCAG extremes', () => {
    expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 6);
    expect(contrastRatio('#ffffff', '#ffffff')).toBeCloseTo(1, 6);
  });

  it('fails when a colour is lowered below its stated ratio', () => {
    const planted = structuredClone(tokens);
    planted.colors.text['--text'] = '#777777';

    const violations = contrastViolations(planted);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toContain('body text');
  });

  it('throws from assertThemeContrast for the planted case', () => {
    const planted = structuredClone(tokens);
    planted.colors.text['--text'] = '#777777';
    expect(() => assertThemeContrast(planted)).toThrow(/body text/);
  });

  it('rejects malformed colours', () => {
    expect(() => contrastRatio('not-a-colour', '#000000')).toThrow(
      /invalid colour/,
    );
  });
});
