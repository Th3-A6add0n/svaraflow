/**
 * ThemeGuard: WCAG 2.x contrast checks for the design-system token pairs.
 *
 * The design system states ratios to one decimal place, so the computed ratio
 * is rounded to one decimal before it is compared with the stated minimum.
 */

export interface ContrastPair {
  role: string;
  foreground: string;
  background: string;
  minimum: number;
}

export interface Tokens {
  colors: Record<string, Record<string, string>>;
  contrast: ContrastPair[];
}

function parseHex(hex: string): [number, number, number] {
  const match = /^(?:#)?([0-9a-f]{6})(?:[0-9a-f]{2})?$/i.exec(hex.trim());
  if (!match) {
    throw new Error(`invalid colour: ${hex}`);
  }
  const value = match[1];
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ];
}

function linearChannel(value: number): number {
  const channel = value / 255;
  return channel <= 0.04045
    ? channel / 12.92
    : ((channel + 0.055) / 1.055) ** 2.4;
}

export function relativeLuminance(hex: string): number {
  const [red, green, blue] = parseHex(hex).map(linearChannel);
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

export function contrastRatio(foreground: string, background: string): number {
  const first = relativeLuminance(foreground);
  const second = relativeLuminance(background);
  const lighter = Math.max(first, second);
  const darker = Math.min(first, second);
  return (lighter + 0.05) / (darker + 0.05);
}

export function flattenColors(tokens: Tokens): Record<string, string> {
  const colors: Record<string, string> = {};
  for (const group of Object.values(tokens.colors)) {
    Object.assign(colors, group);
  }
  return colors;
}

export function contrastViolations(tokens: Tokens): string[] {
  const colors = flattenColors(tokens);
  const violations: string[] = [];

  for (const pair of tokens.contrast) {
    const foreground = colors[pair.foreground];
    const background = colors[pair.background];
    if (!foreground || !background) {
      throw new Error(`missing colour for contrast role: ${pair.role}`);
    }

    const ratio = contrastRatio(foreground, background);
    const rounded = Math.round(ratio * 10) / 10;
    if (rounded < pair.minimum) {
      violations.push(
        `${pair.role}: ${rounded.toFixed(1)}:1 is below the stated ` +
          `${pair.minimum.toFixed(1)}:1`,
      );
    }
  }

  return violations;
}

export function assertThemeContrast(tokens: Tokens): void {
  const violations = contrastViolations(tokens);
  if (violations.length > 0) {
    throw new Error(`ThemeGuard failed:\n${violations.join("\n")}`);
  }
}
