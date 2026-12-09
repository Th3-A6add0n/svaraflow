import { defaultStyle } from './bridge';
import { CaptionPreview } from './components/CaptionPreview';
import type { Chunk } from './types';

const SAMPLES: Array<{ code: string; name: string; text: string; rtl?: boolean }> = [
  { code: 'hinglish', name: 'Hinglish', text: 'Aaj hum baat karenge is naye episode ke baare mein.' },
  { code: 'hi', name: 'Hindi', text: 'आज हम बात करेंगे इस नए एपिसोड के बारे में।' },
  { code: 'bn', name: 'Bengali', text: 'আজ আমরা নতুন এপিসোড নিয়ে কথা বলব।' },
  { code: 'te', name: 'Telugu', text: 'ఈరోజు మనం కొత్త ఎపిసోడ్ గురించి మాట్లాడుతాము.' },
  { code: 'ta', name: 'Tamil', text: 'இன்று நாம் புதிய அத்தியாயம் பற்றி பேசுவோம்.' },
  { code: 'ml', name: 'Malayalam', text: 'ഇന്ന് നമ്മൾ പുതിയ എപ്പിസോഡിനെക്കുറിച്ച് സംസാരിക്കും.' },
  { code: 'kn', name: 'Kannada', text: 'ಇಂದು ನಾವು ಹೊಸ ಸಂಚಿಕೆಯ ಬಗ್ಗೆ ಮಾತನಾಡುತ್ತೇವೆ.' },
  { code: 'ar', name: 'Arabic', text: 'اليوم سنتحدث عن الحلقة الجديدة.', rtl: true },
  { code: 'ur', name: 'Urdu', text: 'آج ہم نئی قسط کے بارے میں بات کریں گے۔', rtl: true },
  { code: 'th', name: 'Thai', text: 'วันนี้เราจะพูดคุยเกี่ยวกับตอนใหม่' },
  { code: 'zh', name: 'Chinese', text: '今天我们来聊聊新的一集。' },
  { code: 'ja', name: 'Japanese', text: '今日は新しいエピソードについて話します。' },
  { code: 'ko', name: 'Korean', text: '오늘은 새 에피소드에 대해 이야기해요.' },
];

function chunkFor(text: string): Chunk[] {
  const words = text.split(/\s+/).filter(Boolean).map((word, index) => ({
    text: word,
    startMs: index * 400,
    endMs: index * 400 + 360,
    estimated: false,
  }));
  return [{ id: 'sample', words, hidden: false, locked: false }];
}

export function PreviewGallery() {
  const style = defaultStyle();
  return (
    <main className="content preview-gallery">
      <h1 className="page-title">Caption preview goldens</h1>
      <p className="page-subtitle">
        One fixed line per v1 script. Screenshots compare on Windows with the
        installed Noto and system fallback fonts.
      </p>
      <div className="preview-gallery__grid">
        {SAMPLES.map((sample) => (
          <section key={sample.code} className="preview-gallery__item" data-testid={`script-${sample.code}`}>
            <h2>
              {sample.name} <code>{sample.code}</code>
            </h2>
            <CaptionPreview
              style={{ ...style, layout: { ...style.layout, fontSizePx: 48, yPct: 60 } }}
              chunks={chunkFor(sample.text)}
              language={sample.code}
              aspectRatio={16 / 9}
              testId={`preview-${sample.code}`}
            />
          </section>
        ))}
      </div>
    </main>
  );
}
