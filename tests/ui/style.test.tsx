import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { CaptionPreview } from '../../app/ui/src/components/CaptionPreview';
import { PositionSize, StyleEditor } from '../../app/ui/src/components/StyleEditor';
import { defaultStyle } from '../../app/ui/src/bridge';
import type { Chunk } from '../../app/ui/src/types';

const chunks: Chunk[] = [
  {
    id: 'c1',
    words: [
      { text: 'आज', startMs: 0, endMs: 300, estimated: false },
      { text: 'हम', startMs: 320, endMs: 500, estimated: false },
    ],
    hidden: false,
    locked: false,
  },
];

describe('caption style and position', () => {
  it('edits every style tab and reports changes', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const onSavePreset = vi.fn();
    render(
      <StyleEditor
        open
        style={defaultStyle()}
        language="hi"
        chunks={chunks}
        onChange={onChange}
        onClose={() => undefined}
        onApply={() => undefined}
        onSavePreset={onSavePreset}
      />,
    );
    const dialog = screen.getByRole('dialog', { name: 'Caption style' });
    expect(within(dialog).getByTestId('style-preview')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('tab', { name: 'Font' }));
    expect(within(dialog).getByRole('combobox', { name: 'Font family' })).toBeInTheDocument();
    await user.click(within(dialog).getByRole('tab', { name: 'Animation' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Animation master switch' }));
    await user.click(within(dialog).getByRole('tab', { name: 'Transition' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Transition master switch' }));
    await user.click(within(dialog).getByRole('tab', { name: 'Outline' }));
    const thickness = within(dialog).getByRole('spinbutton', { name: 'Thickness' });
    await user.clear(thickness);
    await user.type(thickness, '3');
    await user.tab();
    await user.click(within(dialog).getByRole('tab', { name: 'Text box' }));
    const padding = within(dialog).getByRole('spinbutton', { name: 'Horizontal padding' });
    await user.clear(padding);
    await user.type(padding, '10');
    await user.tab();
    await user.click(within(dialog).getByRole('tab', { name: 'Text format' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Italic' }));
    await user.click(within(dialog).getByRole('button', { name: 'Apply style' }));
    expect(onChange).toHaveBeenCalledWith(
      expect.objectContaining({
        animation: expect.objectContaining({ enabled: true }),
        transition: expect.objectContaining({ enabled: true }),
        outline: expect.objectContaining({ thicknessPx: 3 }),
        box: expect.objectContaining({ padXPct: 10 }),
        format: expect.objectContaining({ italic: true }),
      }),
    );
    await user.click(within(dialog).getByRole('button', { name: 'Apply and save as preset' }));
    expect(onSavePreset).toHaveBeenCalledOnce();
  });

  it('stages edits until Apply and Cancel discards the draft', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const onClose = vi.fn();
    render(
      <StyleEditor
        open
        style={defaultStyle()}
        language="hi"
        chunks={chunks}
        onChange={onChange}
        onClose={onClose}
        onApply={() => undefined}
        onSavePreset={() => undefined}
      />,
    );
    const dialog = screen.getByRole('dialog', { name: 'Caption style' });
    await user.click(within(dialog).getByRole('tab', { name: 'Text format' }));
    await user.click(within(dialog).getByRole('switch', { name: 'Italic' }));
    expect(onChange).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(onChange).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('position modal exposes safe zones and borders', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <PositionSize
        open
        style={defaultStyle()}
        language="ar"
        chunks={chunks}
        onChange={onChange}
        onClose={() => undefined}
      />,
    );
    const dialog = screen.getByRole('dialog', { name: 'Position and size' });
    expect(within(dialog).getByTestId('position-preview')).toHaveAttribute('dir', 'rtl');
    await user.click(within(dialog).getByRole('checkbox', { name: 'TikTok' }));
    expect(onChange).toHaveBeenCalledWith(
      expect.objectContaining({
        layout: expect.objectContaining({ safeZones: expect.arrayContaining(['tiktok']) }),
      }),
    );
    await user.click(within(dialog).getByRole('switch', { name: 'Show borders around text' }));
    expect(onChange).toHaveBeenCalled();
  });

  it('preview applies uppercase, italic and highlight', () => {
    const style = defaultStyle();
    style.format.uppercase = true;
    style.format.italic = true;
    style.animation.enabled = true;
    style.animation.highlight.enabled = true;
    style.animation.highlight.colorHex = '#5FD8C4';
    render(<CaptionPreview style={style} chunks={chunks} language="hi" testId="preview" />);
    const frame = screen.getByTestId('preview');
    expect(frame).toHaveAttribute('dir', 'ltr');
    const caption = frame.querySelector('.caption-frame__caption');
    expect(caption).toHaveClass('is-uppercase');
    expect(caption).toHaveClass('is-italic');
    expect(caption?.querySelector('span')).toHaveStyle({ color: '#5FD8C4' });
  });
});
