import { useEffect, useState } from 'react';

import type { CaptionStyle, Chunk } from '../types';
import {
  Button,
  Modal,
  NumberField,
  Select,
  Slider,
  Tabs,
  Toggle,
} from '../ui';
import { CaptionPreview } from './CaptionPreview';
import { COPY } from '../strings';

const FONT_CHOICES = [
  'Poppins',
  'Inter',
  'Noto Sans',
  'Noto Sans Devanagari',
  'Noto Sans Bengali',
  'Noto Sans Telugu',
  'Noto Sans Tamil',
  'Noto Sans Malayalam',
  'Noto Sans Kannada',
  'Noto Sans Arabic',
  'Noto Nastaliq Urdu',
  'Noto Sans Thai',
  'Noto Sans SC',
  'Noto Sans JP',
  'Noto Sans KR',
];

function ColorField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <label className="color-field">
      <span className="field__label">{label}</span>
      <input
        type="color"
        aria-label={label}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
      <code>{value}</code>
    </label>
  );
}

export interface StyleEditorProps {
  open: boolean;
  style: CaptionStyle;
  language: string;
  chunks: Chunk[];
  onChange: (style: CaptionStyle) => void;
  onClose: () => void;
  onApply: () => void;
  onSavePreset: (style: CaptionStyle) => Promise<boolean>;
}

export function StyleEditor({
  open,
  style: initialStyle,
  language,
  chunks,
  onChange,
  onClose,
  onApply,
  onSavePreset,
}: StyleEditorProps) {
  const [tab, setTab] = useState('font');
  const [draft, setDraft] = useState(initialStyle);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (open) setDraft(initialStyle);
  }, [open, initialStyle]);
  const patch = (next: Partial<CaptionStyle>) => setDraft({ ...draft, ...next });

  return (
    <Modal
      open={open}
      title={COPY.styleEditor.captionStyle}
      width="large"
      onRequestClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {COPY.styleEditor.cancel}</Button>
          <Button
            variant="secondary"
            loading={saving}
            onClick={async () => {
              onChange(draft);
              setSaving(true);
              try {
                if (await onSavePreset(draft)) onApply();
              } finally {
                setSaving(false);
              }
            }}
          >
            {COPY.styleEditor.applyAndSaveAsPreset}</Button>
          <Button variant="primary" onClick={() => { onChange(draft); onApply(); }}>
            {COPY.styleEditor.applyStyle}</Button>
        </>
      }
    >
      <CaptionPreview style={draft} chunks={chunks} language={language} testId="style-preview" />
      <Tabs
        tabs={[
          { id: 'font', label: COPY.styleEditor.font },
          { id: 'animation', label: COPY.styleEditor.animation },
          { id: 'transition', label: COPY.styleEditor.transition },
          { id: 'format', label: COPY.styleEditor.textFormat },
          { id: 'outline', label: COPY.styleEditor.outline },
          { id: 'box', label: COPY.styleEditor.textBox },
        ]}
        active={tab}
        onChange={setTab}
      />
      <div role="tabpanel" id={`panel-${tab}`} aria-labelledby={`tab-${tab}`} className="style-panel">
        {tab === 'font' ? (
          <>
            <Select
              label={COPY.styleEditor.fontFamily}
              value={draft.font.family}
              options={FONT_CHOICES.map((family) => ({ value: family, label: family }))}
              onChange={(family) => patch({ font: { ...draft.font, family } })}
            />
            <ColorField
              label={COPY.styleEditor.textColour}
              value={draft.font.colorHex}
              onChange={(colorHex) => patch({ font: { ...draft.font, colorHex } })}
            />
          </>
        ) : null}
        {tab === 'animation' ? (
          <>
            <Toggle
              label={COPY.styleEditor.animationMasterSwitch}
              checked={draft.animation.enabled}
              onChange={(enabled) => patch({ animation: { ...draft.animation, enabled } })}
            />
            <Toggle
              label={COPY.styleEditor.colouredWordHighlight}
              checked={draft.animation.highlight.enabled}
              onChange={(enabled) =>
                patch({
                  animation: {
                    ...draft.animation,
                    highlight: { ...draft.animation.highlight, enabled },
                  },
                })
              }
            />
            <ColorField
              label={COPY.styleEditor.highlightColour}
              value={draft.animation.highlight.colorHex}
              onChange={(colorHex) =>
                patch({
                  animation: {
                    ...draft.animation,
                    highlight: { ...draft.animation.highlight, colorHex },
                  },
                })
              }
            />
            <Toggle
              label={COPY.styleEditor.biggerFont}
              checked={draft.animation.biggerFont}
              onChange={(biggerFont) =>
                patch({ animation: { ...draft.animation, biggerFont } })
              }
            />
            <Toggle
              label={COPY.styleEditor.floatingText}
              checked={draft.animation.floating}
              onChange={(floating) => patch({ animation: { ...draft.animation, floating } })}
            />
          </>
        ) : null}
        {tab === 'transition' ? (
          <>
            <Toggle
              label={COPY.styleEditor.transitionMasterSwitch}
              checked={draft.transition.enabled}
              onChange={(enabled) => patch({ transition: { ...draft.transition, enabled } })}
            />
            <Toggle
              label={COPY.styleEditor.zoomIn}
              checked={draft.transition.zoomIn}
              onChange={(zoomIn) => patch({ transition: { ...draft.transition, zoomIn } })}
            />
            <Toggle
              label={COPY.styleEditor.blurIn}
              checked={draft.transition.blurIn}
              onChange={(blurIn) => patch({ transition: { ...draft.transition, blurIn } })}
            />
          </>
        ) : null}
        {tab === 'format' ? (
          <>
            <Toggle
              label={COPY.styleEditor.removePunctuation}
              checked={draft.format.removePunctuation}
              onChange={(removePunctuation) =>
                patch({ format: { ...draft.format, removePunctuation } })
              }
            />
            <Toggle
              label={COPY.styleEditor.uppercase}
              checked={draft.format.uppercase}
              onChange={(uppercase) => patch({ format: { ...draft.format, uppercase } })}
            />
            <Toggle
              label={COPY.styleEditor.italic}
              checked={draft.format.italic}
              onChange={(italic) => patch({ format: { ...draft.format, italic } })}
            />
            <Toggle
              label={COPY.styleEditor.glow}
              checked={draft.format.glow}
              onChange={(glow) => patch({ format: { ...draft.format, glow } })}
            />
          </>
        ) : null}
        {tab === 'outline' ? (
          <>
            <Toggle
              label={COPY.styleEditor.outline}
              checked={draft.outline.enabled}
              onChange={(enabled) => patch({ outline: { ...draft.outline, enabled } })}
            />
            <ColorField
              label={COPY.styleEditor.outlineColour}
              value={draft.outline.colorHex}
              onChange={(colorHex) => patch({ outline: { ...draft.outline, colorHex } })}
            />
            <NumberField
              label={COPY.styleEditor.thickness}
              value={draft.outline.thicknessPx}
              min={0}
              max={20}
              step={0.5}
              unit="px"
              onValueChange={(thicknessPx) =>
                patch({ outline: { ...draft.outline, thicknessPx } })
              }
            />
          </>
        ) : null}
        {tab === 'box' ? (
          <>
            <Toggle
              label={COPY.styleEditor.textBox}
              checked={draft.box.enabled}
              onChange={(enabled) => patch({ box: { ...draft.box, enabled } })}
            />
            <ColorField
              label={COPY.styleEditor.boxColour}
              value={draft.box.colorHex}
              onChange={(colorHex) => patch({ box: { ...draft.box, colorHex } })}
            />
            <div className="flow-grid flow-grid--two">
              <NumberField
                label={COPY.styleEditor.horizontalPadding}
                value={draft.box.padXPct}
                min={0}
                max={40}
                unit="%"
                onValueChange={(padXPct) => patch({ box: { ...draft.box, padXPct } })}
              />
              <NumberField
                label={COPY.styleEditor.verticalPadding}
                value={draft.box.padYPct}
                min={0}
                max={40}
                unit="%"
                onValueChange={(padYPct) => patch({ box: { ...draft.box, padYPct } })}
              />
              <NumberField
                label={COPY.styleEditor.opacity}
                value={draft.box.opacityPct}
                min={0}
                max={100}
                unit="%"
                onValueChange={(opacityPct) => patch({ box: { ...draft.box, opacityPct } })}
              />
              <NumberField
                label={COPY.styleEditor.cornerRadius}
                value={draft.box.radiusPct}
                min={0}
                max={50}
                unit="%"
                onValueChange={(radiusPct) => patch({ box: { ...draft.box, radiusPct } })}
              />
            </div>
          </>
        ) : null}
      </div>
    </Modal>
  );
}

const SAFE_ZONES = [
  { id: 'action', label: COPY.styleEditor.actionSafe },
  { id: 'title', label: COPY.styleEditor.titleSafe },
  { id: 'tiktok', label: COPY.styleEditor.tikTok },
  { id: 'reels', label: COPY.styleEditor.reels },
  { id: 'shorts', label: COPY.styleEditor.shorts },
];

export interface PositionSizeProps {
  open: boolean;
  style: CaptionStyle;
  language: string;
  chunks: Chunk[];
  onChange: (style: CaptionStyle) => void;
  onClose: () => void;
}

export function PositionSize({
  open,
  style,
  language,
  chunks,
  onChange,
  onClose,
}: PositionSizeProps) {
  const patch = (next: Partial<CaptionStyle>) => onChange({ ...style, ...next });
  return (
    <Modal
      open={open}
      title={COPY.styleEditor.positionAndSize}
      width="large"
      onRequestClose={onClose}
      footer={
        <Button variant="primary" onClick={onClose}>
          {COPY.styleEditor.done}</Button>
      }
    >
      <CaptionPreview
        style={style}
        chunks={chunks}
        language={language}
        safeZones={style.layout.safeZones}
        showBorders={style.layout.showBorders}
        testId="position-preview"
        onPositionChange={(yPct) => patch({ layout: { ...style.layout, yPct } })}
      />
      <Slider
        label={COPY.styleEditor.fontSize}
        value={style.layout.fontSizePx}
        min={16}
        max={200}
        unit="px"
        onChange={(fontSizePx) => patch({ layout: { ...style.layout, fontSizePx } })}
      />
      <Slider
        label={COPY.styleEditor.numberOfLines}
        value={style.layout.lines}
        min={1}
        max={2}
        onChange={(lines) => patch({ layout: { ...style.layout, lines } })}
      />
      <Slider
        label={COPY.styleEditor.maxWidth}
        value={style.layout.maxWidthPct}
        min={20}
        max={100}
        unit="%"
        onChange={(maxWidthPct) => patch({ layout: { ...style.layout, maxWidthPct } })}
      />
      <Slider
        label={COPY.styleEditor.yPosition}
        value={style.layout.yPct}
        min={5}
        max={95}
        unit="%"
        onChange={(yPct) => patch({ layout: { ...style.layout, yPct } })}
      />
      <Toggle
        label={COPY.styleEditor.showBordersAroundText}
        checked={style.layout.showBorders}
        onChange={(showBorders) => patch({ layout: { ...style.layout, showBorders } })}
      />
      <fieldset className="safe-zones">
        <legend className="field__label">{COPY.styleEditor.platformSafeZones}</legend>
        {SAFE_ZONES.map((zone) => (
          <label key={zone.id} className="safe-zones__item">
            <input
              type="checkbox"
              checked={style.layout.safeZones.includes(zone.id)}
              onChange={(event) =>
                patch({
                  layout: {
                    ...style.layout,
                    safeZones: event.target.checked
                      ? [...style.layout.safeZones, zone.id]
                      : style.layout.safeZones.filter((id) => id !== zone.id),
                  },
                })
              }
            />
            {zone.label}
          </label>
        ))}
      </fieldset>
    </Modal>
  );
}


