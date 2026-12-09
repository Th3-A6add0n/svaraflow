import type { CaptionStyle, Chunk } from '../types';

const SCRIPT_FONTS: Record<string, string> = {
  hi: '"Noto Sans Devanagari", "Nirmala UI", sans-serif',
  mr: '"Noto Sans Devanagari", "Nirmala UI", sans-serif',
  bn: '"Noto Sans Bengali", "Nirmala UI", sans-serif',
  te: '"Noto Sans Telugu", "Nirmala UI", sans-serif',
  ta: '"Noto Sans Tamil", "Nirmala UI", sans-serif',
  ml: '"Noto Sans Malayalam", "Nirmala UI", sans-serif',
  kn: '"Noto Sans Kannada", "Nirmala UI", sans-serif',
  ar: '"Noto Sans Arabic", "Segoe UI", sans-serif',
  ur: '"Noto Nastaliq Urdu", "Noto Sans Arabic", "Segoe UI", sans-serif',
  th: '"Noto Sans Thai", "Leelawadee UI", sans-serif',
  zh: '"Noto Sans SC", "Microsoft YaHei", sans-serif',
  ja: '"Noto Sans JP", "Yu Gothic", sans-serif',
  ko: '"Noto Sans KR", "Malgun Gothic", sans-serif',
};

const RTL = new Set(['ar', 'ur']);

export interface CaptionPreviewProps {
  style: CaptionStyle;
  chunks: Chunk[];
  language: string;
  aspectRatio?: number;
  safeZones?: string[];
  showBorders?: boolean;
  onPositionChange?: (yPct: number) => void;
  testId?: string;
}

function zoneStyle(zone: string): { left: string; top: string; right: string; bottom: string } | null {
  switch (zone) {
    case 'action':
      return { left: '5%', top: '5%', right: '5%', bottom: '5%' };
    case 'title':
      return { left: '10%', top: '10%', right: '10%', bottom: '10%' };
    case 'tiktok':
      return { left: '6%', top: '10%', right: '18%', bottom: '16%' };
    case 'reels':
      return { left: '6%', top: '14%', right: '6%', bottom: '20%' };
    case 'shorts':
      return { left: '6%', top: '8%', right: '6%', bottom: '22%' };
    default:
      return null;
  }
}

export function CaptionPreview({
  style,
  chunks,
  language,
  aspectRatio = 16 / 9,
  safeZones = [],
  showBorders = false,
  onPositionChange,
  testId = 'caption-preview',
}: CaptionPreviewProps) {
  const chunk = chunks[0];
  const words = (chunk?.words ?? []).map((word) => ({
    ...word,
    text: style.format.removePunctuation
      ? word.text.replace(/[.,!?;:'"()[\]{}<>…—–\-।॥“”‘’]/g, '').trim() || word.text
      : word.text,
  }));
  const fontFamily = SCRIPT_FONTS[language] ?? `${style.font.family}, "Inter", system-ui, sans-serif`;
  const rtl = RTL.has(language);
  const lines = chunk?.lines;
  const text = words.map((word) => word.text).join(' ');
  const box = style.box;
  const outline = style.outline;
  const animation = style.animation;

  return (
    <div
      className="caption-frame"
      data-testid={testId}
      dir={rtl ? 'rtl' : 'ltr'}
      style={{ aspectRatio: `${aspectRatio}` }}
      onPointerDown={
        onPositionChange
          ? (event) => {
              const rect = event.currentTarget.getBoundingClientRect();
              const yPct = Math.round((1 - (event.clientY - rect.top) / rect.height) * 100);
              onPositionChange(Math.max(5, Math.min(95, yPct)));
            }
          : undefined
      }
    >
      <div className="caption-frame__background" aria-hidden="true" />
      {safeZones.map((zone) => {
        const geometry = zoneStyle(zone);
        if (!geometry) return null;
        return (
          <div
            key={zone}
            className={`caption-frame__safe caption-frame__safe--${zone}`}
            style={geometry}
            aria-hidden="true"
          >
            <span>{zone}</span>
          </div>
        );
      })}
      <div
        className={`caption-frame__caption ${style.format.uppercase ? 'is-uppercase' : ''} ${
          style.format.italic ? 'is-italic' : ''
        } ${animation.biggerFont ? 'is-bigger' : ''} ${
          animation.floating ? 'is-floating' : ''
        }`.trim()}
        style={{
          bottom: `${100 - style.layout.yPct}%`,
          maxWidth: `${style.layout.maxWidthPct}%`,
          fontFamily,
          color: style.font.colorHex,
          fontSize: `${Math.max(14, style.layout.fontSizePx / 2)}px`,
          lineHeight: style.layout.lines > 1 ? 1.22 : 1.1,
          backgroundColor: box.enabled
            ? `${box.colorHex}${Math.round((box.opacityPct / 100) * 255)
                .toString(16)
                .padStart(2, '0')}`
            : undefined,
          padding: box.enabled
            ? `${box.padYPct}% ${box.padXPct}%`
            : undefined,
          borderRadius: box.enabled ? `${box.radiusPct}%` : undefined,
          border: showBorders ? '1px dashed var(--mint)' : undefined,
          WebkitTextStroke: outline.enabled
            ? `${outline.thicknessPx}px ${outline.colorHex}`
            : undefined,
          textShadow: style.format.glow
            ? `0 0 12px ${style.font.colorHex}`
            : outline.enabled
              ? undefined
              : '0 2px 6px rgb(0 0 0 / 70%)',
          textAlign: 'center',
          opacity: animation.floating ? 0.96 : 1,
        }}
      >
        {lines
          ? lines.map((line, index) => (
              <div key={index}>{line.join(' ')}</div>
            ))
          : words.map((word, index) => (
              <span
                key={`${word.text}-${index}`}
                style={
                  animation.enabled && animation.highlight.enabled && index === 0
                    ? { color: animation.highlight.colorHex }
                    : undefined
                }
              >
                {word.text}
                {index < words.length - 1 ? ' ' : ''}
              </span>
            ))}
      </div>
      {text && style.format.removePunctuation ? (
        <span className="sr-only">{text.replace(/[.,!?;:'"()[\]{}]/g, '')}</span>
      ) : null}    </div>
  );
}
