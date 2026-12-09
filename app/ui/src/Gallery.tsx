import { useState } from 'react';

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
} from './ui';
import { Settings, X, Play, Scissors } from 'lucide-react';

const peaks = Array.from({ length: 200 }, (_, index) => {
  const amplitude = Math.abs(Math.sin(index / 9)) * 0.7 + 0.05;
  return { startMs: index * 100, min: -amplitude, max: amplitude };
});

const remove = [
  { startMs: 8_000, endMs: 12_000 },
  { startMs: 22_000, endMs: 25_000 },
];
const margins = [
  { startMs: 7_700, endMs: 8_000 },
  { startMs: 12_000, endMs: 12_300 },
];

export function Gallery() {
  const [threshold, setThreshold] = useState(-26);
  const [toggle, setToggle] = useState(true);
  const [segment, setSegment] = useState<'entire' | 'inout' | 'selected'>('entire');
  const [slider, setSlider] = useState(42);
  const [number, setNumber] = useState(350);
  const [text, setText] = useState('');
  const [language, setLanguage] = useState('hinglish');
  const [chip, setChip] = useState(true);
  const [tab, setTab] = useState('font');
  const [modal, setModal] = useState(false);
  const [checked, setChecked] = useState(true);
  const [track, setTrack] = useState(true);

  return (
    <main className="content gallery">
      <h1 className="page-title">Design system gallery</h1>
      <p className="page-subtitle">
        Every primitive in every state. This page exists only in the Vite dev server.
      </p>

      <Card title="Buttons" help="Primary, secondary, ghost, danger, loading, disabled.">
        <div className="gallery__row">
          <Button variant="primary">Primary</Button>
          <Button variant="secondary">Secondary</Button>
          <Button variant="ghost">Ghost</Button>
          <Button variant="danger">Danger</Button>
          <Button variant="primary" loading>
            Saving
          </Button>
          <Button variant="secondary" disabled>
            Disabled
          </Button>
          <IconButton label="Settings">
            <Settings size={20} strokeWidth={1.75} />
          </IconButton>
          <Tooltip label="Tooltip after 600 ms">
            <Button variant="secondary">Hover me</Button>
          </Tooltip>
        </div>
      </Card>

      <Card title="Controls" help="Toggle, slider, number, text, segmented, select.">
        <div className="gallery__grid">
          <Toggle label="Reduce motion" checked={toggle} onChange={setToggle} help="Follows the OS too." />
          <Toggle label="Disabled toggle" checked={false} onChange={() => undefined} disabled />
          <Slider label="Playback speed" value={slider} min={100} max={200} step={10} unit="% " onChange={setSlider} />
          <NumberField
            label="Remove silences longer than"
            value={number}
            min={0}
            max={5000}
            unit="ms"
            onValueChange={setNumber}
          />
          <NumberField
            label="Invalid field"
            value={10}
            min={0}
            max={5}
            onValueChange={() => undefined}
            error="Use a value between 0 and 5"
          />
          <TextField label="Search" value={text} onChange={setText} placeholder="Type here" />
          <TextField label="Error field" value="bad value" onChange={() => undefined} error="That value is not allowed" />
          <SegmentedControl
            label="Scope"
            value={segment}
            options={[
              { value: 'entire', label: 'Entire timeline' },
              { value: 'inout', label: 'In/Out points' },
              { value: 'selected', label: 'Selected clips' },
            ]}
            onChange={setSegment}
          />
          <Select
            label="Compute"
            value="auto"
            options={[
              { value: 'auto', label: 'Auto' },
              { value: 'gpu', label: 'GPU' },
              { value: 'cpu', label: 'CPU' },
            ]}
            onChange={() => undefined}
          />
          <SearchableList
            label="Language"
            value={language}
            onChange={setLanguage}
            options={[
              { value: 'hinglish', label: 'Hinglish (Roman)', description: 'Hinglish pack' },
              { value: 'hi', label: 'Hindi (Devanagari)', description: 'Indic pack' },
              { value: 'en', label: 'English', description: 'Global pack' },
              { value: 'ja', label: 'Japanese', description: 'Global pack' },
            ]}
          />
        </div>
      </Card>

      <Card title="Chips, steps and tabs">
        <div className="gallery__row">
          <Chip label="aaj" selected={chip} onClick={() => setChip(!chip)} />
          <Chip label="hum" />
          <Chip label="baat" selected />
          <Chip label="editing" editing onEdit={() => undefined} />
        </div>
        <Stepper
          steps={[
            { id: 'one', label: 'Sections' },
            { id: 'two', label: 'Settings' },
            { id: 'three', label: 'Run' },
          ]}
          current={1}
        />
        <Tabs
          tabs={[
            { id: 'font', label: 'Font' },
            { id: 'animation', label: 'Animation' },
            { id: 'outline', label: 'Outline' },
          ]}
          active={tab}
          onChange={setTab}
        />
      </Card>

      <Card title="Feedback">
        <div className="gallery__stack">
          <Banner kind="info" title="Info">Information with an icon.</Banner>
          <Banner kind="success">Saved successfully.</Banner>
          <Banner kind="warning" title="Warning">A locked track is still allowed.</Banner>
          <Banner kind="error" title="Backup failed" action={<Button variant="secondary">Retry</Button>}>
            The backup could not be created.
          </Banner>
          <Progress label="Analysing" value={42} etaMs={8_000} />
          <Progress label="Waiting for the host" indeterminate />
          <Toast kind="warning" message="A warning toast" onClose={() => undefined} />
          <div className="gallery__row">
            <Button variant="primary" onClick={() => setModal(true)}>
              Open modal
            </Button>
            <Menu
              label="More"
              items={[
                { id: 'play', label: 'Play', onSelect: () => undefined, icon: <Play size={16} /> },
                { id: 'cut', label: 'Cut', onSelect: () => undefined, icon: <Scissors size={16} /> },
                { id: 'delete', label: 'Delete', onSelect: () => undefined, disabled: true, icon: <X size={16} /> },
              ]}
            />
            <ContextMenu
              label="Word actions"
              items={[
                { id: 'edit', label: 'Edit word', onSelect: () => undefined },
                { id: 'remove', label: 'Remove word', onSelect: () => undefined },
              ]}
            >
              <Button variant="secondary">Right-click the word chip</Button>
            </ContextMenu>
          </div>
        </div>
      </Card>

      <Card title="Waveform and range">
        <WaveformView
          durationMs={40_000}
          peaks={peaks}
          remove={remove}
          margins={margins}
          thresholdDb={threshold}
          autoThreshold={false}
          onThresholdChange={setThreshold}
          playheadMs={15_000}
        />
        <RangeStrip durationMs={40_000} range={{ startMs: 5_000, endMs: 25_000 }} playheadMs={15_000} />
        <div className="gallery__tracks">
          <TrackRow name="A1 · Dialogue" checked={track} onCheckedChange={setTrack} seed={1} />
          <TrackRow name="A2 · Music" checked={checked} onCheckedChange={setChecked} locked seed={4} />
        </div>
      </Card>

      <Modal
        open={modal}
        title="Example modal"
        onRequestClose={() => setModal(false)}
        footer={
          <>
            <Button variant="ghost" onClick={() => setModal(false)}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => setModal(false)}>
              Apply
            </Button>
          </>
        }
      >
        <p>Focus is trapped. Escape and the scrim request a close.</p>
        <TextField label="Inside the modal" value="" onChange={() => undefined} />
      </Modal>
    </main>
  );
}
