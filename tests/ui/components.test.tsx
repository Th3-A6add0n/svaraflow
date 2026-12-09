import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { useState } from 'react';
import { fireEvent, render, screen, waitFor, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import {
  Banner,
  Button,
  Card,
  Chip,
  ContextMenu,
  IconButton,
  Menu,
  Modal,
  NumberField,
  Progress,
  RangeStrip,
  SearchableList,
  SegmentedControl,
  Select,
  Slider,
  Stepper,
  Tabs,
  TextField,
  Toast,
  Toggle,
  Tooltip,
  TrackRow,
  WaveformView,
} from '../../app/ui/src/ui';

const designCss = readFileSync(resolve(process.cwd(), 'src/design.css'), 'utf8');
const appCss = readFileSync(resolve(process.cwd(), 'src/app.css'), 'utf8');

describe('buttons', () => {
  it('renders each variant and calls onClick', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <div>
        <Button variant="primary" onClick={onClick}>
          Go
        </Button>
        <Button variant="secondary">Second</Button>
        <Button variant="ghost">Ghost</Button>
        <Button variant="danger">Danger</Button>
      </div>,
    );
    expect(screen.getByRole('button', { name: 'Go' })).toHaveClass('btn--primary');
    expect(screen.getByRole('button', { name: 'Second' })).toHaveClass('btn--secondary');
    expect(screen.getByRole('button', { name: 'Ghost' })).toHaveClass('btn--ghost');
    expect(screen.getByRole('button', { name: 'Danger' })).toHaveClass('btn--danger');
    await user.click(screen.getByRole('button', { name: 'Go' }));
    expect(onClick).toHaveBeenCalledOnce();
  });

  it('marks loading, busy and disabled state', () => {
    render(
      <Button variant="primary" loading>
        Saving
      </Button>,
    );
    const button = screen.getByRole('button', { name: 'Saving' });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute('aria-busy', 'true');
  });

  it('icon buttons require an accessible label and are keyboard reachable', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <IconButton label="Settings" onClick={onClick}>
        <span aria-hidden="true">S</span>
      </IconButton>,
    );
    const button = screen.getByRole('button', { name: 'Settings' });
    await user.tab();
    expect(button).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onClick).toHaveBeenCalledOnce();
  });
});

describe('controls', () => {
  it('toggles with the label, keyboard and reports disabled', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const { rerender } = render(
      <Toggle label="Reduce motion" checked={false} onChange={onChange} />,
    );
    const toggle = screen.getByRole('switch', { name: 'Reduce motion' });
    await user.click(screen.getByText('Reduce motion'));
    expect(onChange).toHaveBeenCalledWith(true);
    toggle.focus();
    await user.keyboard(' ');
    expect(onChange).toHaveBeenCalledTimes(2);
    rerender(<Toggle label="Reduce motion" checked={false} onChange={onChange} disabled />);
    expect(screen.getByRole('switch')).toBeDisabled();
    expect(screen.getByText('Reduce motion')).toBeInTheDocument();
  });

  it('slider exposes its value and steps with the keyboard', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <Slider label="Speed" value={100} min={100} max={200} step={10} onChange={onChange} />,
    );
    const slider = screen.getByRole('slider', { name: 'Speed' });
    expect(slider).toHaveValue('100');
    slider.focus();
    await user.keyboard('{ArrowRight}');
    expect(onChange).toHaveBeenCalledWith(110);
  });

  it('number field validates on blur and steps on arrows', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <NumberField label="Remove after" value={350} min={0} max={1000} unit="ms" onValueChange={onChange} />,
    );
    const input = screen.getByRole('spinbutton', { name: 'Remove after' });
    await user.clear(input);
    await user.type(input, '2000');
    await user.tab();
    expect(onChange).toHaveBeenLastCalledWith(1000);
    expect(screen.getByRole('alert')).toHaveTextContent('between');
    await user.clear(input);
    await user.type(input, 'abc');
    await user.tab();
    expect(screen.getByRole('alert')).toHaveTextContent('Enter a number');
  });

  it('number field steps with ArrowUp and ArrowDown', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const { rerender } = render(
      <NumberField label="Margin" value={60} min={0} max={500} onValueChange={onChange} />,
    );
    const input = screen.getByRole('spinbutton', { name: 'Margin' });
    await user.click(input);
    await user.keyboard('{ArrowUp}');
    expect(onChange).toHaveBeenCalledWith(61);
    rerender(<NumberField label="Margin" value={61} min={0} max={500} onValueChange={onChange} />);
    await user.keyboard('{ArrowDown}');
    expect(onChange).toHaveBeenCalledWith(60);
  });

  it('text field shows an error and links it', () => {
    render(<TextField label="Find" value="a" onChange={() => undefined} error="No matches" />);
    const input = screen.getByRole('textbox', { name: 'Find' });
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('No matches');
  });

  it('segmented control selects by click and arrow keys', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SegmentedControl
        label="Scope"
        value="entire"
        options={[
          { value: 'entire', label: 'Entire timeline' },
          { value: 'inout', label: 'In/Out points' },
          { value: 'selected', label: 'Selected clips' },
        ]}
        onChange={onChange}
      />,
    );
    expect(screen.getByRole('radio', { name: 'Entire timeline' })).toHaveAttribute(
      'aria-checked',
      'true',
    );
    await user.click(screen.getByRole('radio', { name: 'In/Out points' }));
    expect(onChange).toHaveBeenCalledWith('inout');
    screen.getByRole('radio', { name: 'Entire timeline' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(onChange).toHaveBeenCalledWith('inout');
    expect(screen.getByRole('radio', { name: 'In/Out points' })).toHaveFocus();
    await user.keyboard('{End}');
    expect(screen.getByRole('radio', { name: 'Selected clips' })).toHaveFocus();
    await user.keyboard('{Home}');
    expect(screen.getByRole('radio', { name: 'Entire timeline' })).toHaveFocus();
  });

  it('searchable list filters, selects and handles no matches', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SearchableList
        label="Language"
        value={null}
        onChange={onChange}
        options={[
          { value: 'hinglish', label: 'Hinglish (Roman)', description: 'Hinglish pack' },
          { value: 'hi', label: 'Hindi (Devanagari)', description: 'Indic pack' },
          { value: 'en', label: 'English', description: 'Global pack' },
        ]}
      />,
    );
    const search = screen.getByRole('combobox', { name: 'Language' });
    await user.type(search, 'hin');
    expect(screen.getByRole('option', { name: /Hinglish/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /English/ })).not.toBeInTheDocument();
    await user.keyboard('{ArrowDown}{Enter}');
    expect(onChange).toHaveBeenCalledWith('hi');
    await user.clear(search);
    await user.type(search, 'zzz');
    expect(screen.getByText('Nothing matches that search')).toBeInTheDocument();
  });

  it('select changes value', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <Select
        label="Backend"
        value="auto"
        options={[
          { value: 'auto', label: 'Auto' },
          { value: 'cpu', label: 'CPU' },
        ]}
        onChange={onChange}
      />,
    );
    await user.selectOptions(screen.getByRole('combobox', { name: 'Backend' }), 'cpu');
    expect(onChange).toHaveBeenCalledWith('cpu');
  });
});

describe('structure', () => {
  it('renders card title and help', () => {
    render(
      <Card title="Detection" help="The automatic threshold is highlighted.">
        <p>Body</p>
      </Card>,
    );
    expect(screen.getByRole('heading', { name: 'Detection' })).toBeInTheDocument();
    expect(screen.getByText('The automatic threshold is highlighted.')).toBeInTheDocument();
  });

  it('chips select and edit in place', async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    const onEdit = vi.fn();
    render(
      <div>
        <Chip label="aaj" selected onClick={onClick} />
        <Chip label="hum" editing onEdit={onEdit} />
      </div>,
    );
    expect(screen.getByRole('button', { name: 'aaj' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await user.click(screen.getByRole('button', { name: 'aaj' }));
    expect(onClick).toHaveBeenCalledOnce();
    const input = screen.getByRole('textbox', { name: 'Edit word' });
    await user.clear(input);
    await user.type(input, 'ham{Enter}');
    expect(onEdit).toHaveBeenCalledWith('ham');
  });

  it('stepper marks current and done steps', () => {
    render(
      <Stepper
        steps={[
          { id: 'a', label: 'One' },
          { id: 'b', label: 'Two' },
          { id: 'c', label: 'Three' },
        ]}
        current={1}
      />,
    );
    expect(screen.getByRole('button', { name: /One, done/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Two, current/ })).toHaveAttribute(
      'aria-current',
      'step',
    );
    expect(screen.getByRole('button', { name: /Three, not started/ })).toBeInTheDocument();
  });

  it('tabs move with the arrow keys and expose selection', async () => {
    const user = userEvent.setup();
    function Harness() {
      const [active, setActive] = useState('font');
      return (
        <Tabs
          tabs={[
            { id: 'font', label: 'Font' },
            { id: 'outline', label: 'Outline' },
          ]}
          active={active}
          onChange={setActive}
        />
      );
    }
    render(<Harness />);
    expect(screen.getByRole('tab', { name: 'Font' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    screen.getByRole('tab', { name: 'Font' }).focus();
    await user.keyboard('{ArrowRight}');
    expect(screen.getByRole('tab', { name: 'Outline' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(screen.getByRole('tab', { name: 'Outline' })).toHaveFocus();
    await user.keyboard('{ArrowLeft}');
    expect(screen.getByRole('tab', { name: 'Font' })).toHaveFocus();
  });

  it('menu opens and selects an item', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(
      <Menu
        label="More"
        items={[
          { id: 'play', label: 'Play', onSelect },
          { id: 'cut', label: 'Cut', onSelect: () => undefined, disabled: true },
        ]}
      />,
    );
    await user.click(screen.getByRole('button', { name: 'More' }));
    expect(screen.getByRole('menu')).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: 'Play' }));
    expect(onSelect).toHaveBeenCalledOnce();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'More' }));
    expect(screen.getByRole('menuitem', { name: 'Cut' })).toBeDisabled();
  });

  it('context menu opens on right click and closes on Escape', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(
      <ContextMenu
        label="Word actions"
        items={[{ id: 'edit', label: 'Edit word', onSelect }]}
      >
        <span>Right-click target</span>
      </ContextMenu>,
    );
    fireEvent.contextMenu(screen.getByText('Right-click target'), {
      clientX: 40,
      clientY: 60,
    });
    expect(screen.getByRole('menu', { name: 'Word actions' })).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: 'Edit word' }));
    expect(onSelect).toHaveBeenCalledOnce();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    fireEvent.contextMenu(screen.getByText('Right-click target'));
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('context menu opens from the keyboard, moves and returns focus', async () => {
    const onSelect = vi.fn();
    render(
      <ContextMenu
        label="Word actions"
        items={[
          { id: 'before', label: 'Add word before', onSelect },
          { id: 'after', label: 'Add word after', onSelect },
        ]}
      >
        <button type="button" className="chip">
          word
        </button>
      </ContextMenu>,
    );
    const trigger = screen.getByRole('button', { name: 'word' });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: 'F10', shiftKey: true });
    const menu = screen.getByRole('menu', { name: 'Word actions' });
    await waitFor(() => expect(screen.getByRole('menuitem', { name: 'Add word before' })).toHaveFocus());
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(screen.getByRole('menuitem', { name: 'Add word after' })).toHaveFocus();
    fireEvent.keyDown(menu, { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();
  });
});

describe('feedback and overlays', () => {
  it('banner announces errors and keeps visible text', () => {
    render(
      <>
        <Banner kind="error" title="Backup failed">
          The backup could not be created.
        </Banner>
        <Banner kind="info">Information</Banner>
      </>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Backup failed');
    expect(screen.getByRole('status')).toHaveTextContent('Information');
  });

  it('toast can be dismissed', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<Toast kind="success" message="Saved" onClose={onClose} />);
    await user.click(screen.getByRole('button', { name: 'Dismiss notification' }));
    expect(onClose).toHaveBeenCalledOnce();
  });

  it('tooltip waits for the delay', () => {
    vi.useFakeTimers();
    render(
      <Tooltip label="Helpful" delayMs={600}>
        <button type="button">Target</button>
      </Tooltip>,
    );
    fireEvent.mouseEnter(screen.getByText('Target').parentElement!);
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(600);
    });
    expect(screen.getByRole('tooltip')).toHaveTextContent('Helpful');
    vi.useRealTimers();
  });

  it('modal traps focus, closes on Escape and restores focus', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const { rerender } = render(
      <Modal
        open
        title="Rename transcript"
        onRequestClose={onClose}
        footer={<button type="button">Apply</button>}
      >
        <input aria-label="Name" />
      </Modal>,
    );
    expect(screen.getByRole('dialog', { name: 'Rename transcript' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Close dialog' })).toHaveFocus());
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledOnce();
    rerender(
      <Modal open={false} title="Rename transcript" onRequestClose={onClose}>
        <input aria-label="Name" />
      </Modal>,
    );
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('modal wraps Tab inside the dialog and restores the opener', async () => {
    function Harness() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <button type="button" onClick={() => setOpen(true)}>
            Open editor
          </button>
          <Modal
            open={open}
            title="Editor"
            onRequestClose={() => setOpen(false)}
            footer={<button type="button">Apply</button>}
          >
            <input aria-label="Name" />
          </Modal>
        </>
      );
    }
    const user = userEvent.setup();
    render(<Harness />);
    const opener = screen.getByRole('button', { name: 'Open editor' });
    opener.focus();
    await user.click(opener);
    const dialog = screen.getByRole('dialog', { name: 'Editor' });
    const close = screen.getByRole('button', { name: 'Close dialog' });
    await waitFor(() => expect(close).toHaveFocus());
    fireEvent.keyDown(dialog, { key: 'Tab', shiftKey: true });
    expect(screen.getByRole('button', { name: 'Apply' })).toHaveFocus();
    fireEvent.keyDown(dialog, { key: 'Tab' });
    expect(close).toHaveFocus();
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(opener).toHaveFocus();
  });

  it('progress exposes determinate and indeterminate state', () => {
    const { rerender } = render(<Progress label="Analysing" value={42} etaMs={8_000} />);
    const bar = screen.getByRole('progressbar', { name: 'Analysing' });
    expect(bar).toHaveAttribute('aria-valuenow', '42');
    expect(screen.getByText(/8 s left/)).toBeInTheDocument();
    rerender(<Progress label="Waiting" indeterminate />);
    expect(screen.getByRole('progressbar', { name: 'Waiting' })).not.toHaveAttribute(
      'aria-valuenow',
    );
  });
});

describe('waveform and tracks', () => {
  const peaks = Array.from({ length: 40 }, (_, index) => ({
    startMs: index * 1000,
    min: -0.4,
    max: 0.6,
  }));

  it('threshold is a keyboard slider with dB values', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <WaveformView
        durationMs={40_000}
        peaks={peaks}
        thresholdDb={-26}
        autoThreshold={false}
        onThresholdChange={onChange}
      />,
    );
    const slider = screen.getByRole('slider', { name: 'Silence threshold' });
    expect(slider).toHaveAttribute('aria-valuenow', '-26');
    slider.focus();
    await user.keyboard('{ArrowDown}');
    expect(onChange).toHaveBeenCalledWith(-27);
    await user.keyboard('{PageDown}');
    expect(onChange).toHaveBeenCalledWith(-36);
    await user.keyboard('{Home}');
    expect(onChange).toHaveBeenCalledWith(-120);
  });

  it('range strip describes the selected span', () => {
    render(<RangeStrip durationMs={40_000} range={{ startMs: 5_000, endMs: 25_000 }} />);
    expect(screen.getByRole('img')).toHaveAccessibleName(/Selected range 5 to 25 seconds/);
  });

  it('draws the left margin from marginAfter and the right from marginBefore', () => {
    const { container } = render(
      <WaveformView
        durationMs={1_000}
        peaks={[]}
        remove={[{ startMs: 400, endMs: 600 }]}
        margins={[
          { startMs: 320, endMs: 400 },
          { startMs: 600, endMs: 660 },
        ]}
        thresholdDb={-40}
        autoThreshold
        onThresholdChange={() => undefined}
      />,
    );
    const bands = container.querySelectorAll('.waveform__margin');
    expect(bands).toHaveLength(2);
    expect(bands[0].getAttribute('x')).toBe('320');
    expect(bands[0].getAttribute('width')).toBe('80');
    expect(bands[1].getAttribute('x')).toBe('600');
    expect(bands[1].getAttribute('width')).toBe('60');
  });

  it('track rows toggle inclusion and show the locked warning', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <TrackRow
        name="A2 · Music"
        checked
        locked
        onCheckedChange={onChange}
      />,
    );
    expect(screen.getByText('Locked')).toBeInTheDocument();
    await user.click(screen.getByRole('checkbox', { name: 'Include A2 · Music' }));
    expect(onChange).toHaveBeenCalledWith(false);
  });
});

describe('design rules', () => {
  it('has the focus ring and reduce-motion rules', () => {
    expect(appCss).toContain(':focus-visible');
    expect(appCss).toContain('[data-reduce-motion="true"]');
    expect(appCss).toContain('animation-duration: 0ms');
    expect(designCss).toContain('prefers-reduced-motion');
  });

  it('uses only token variables for colours', () => {
    const offenders = designCss
      .split('\n')
      .filter((line) => /#[0-9a-f]{3,8}\b/i.test(line))
      .filter((line) => !line.trim().startsWith('/*'));
    expect(offenders).toEqual([]);
    expect(designCss).toContain('var(--pink)');
    expect(designCss).toContain('var(--mint)');
  });
});
