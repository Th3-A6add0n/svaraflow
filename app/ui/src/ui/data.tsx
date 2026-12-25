import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { Check, Lock } from 'lucide-react';

import { COPY } from '../strings';
import type { Range, TrackModeChoice, WavePeak } from '../types';
import { SegmentedControl } from './controls';

export interface StepperProps {
  steps: Array<{ id: string; label: string }>;
  current: number;
  onStepClick?: (index: number) => void;
}

export function Stepper({ steps, current, onStepClick }: StepperProps) {
  return (
    <ol className="stepper" aria-label={COPY.ui.progressSteps}>
      {steps.map((step, index) => {
        const status = index < current ? 'done' : index === current ? 'current' : 'future';
        return (
          <li key={step.id} className={`stepper__step stepper__step--${status}`}>
            <button
              type="button"
              className="stepper__dot"
              aria-current={status === 'current' ? 'step' : undefined}
              aria-label={`${step.label}, ${
                status === 'done' ? 'done' : status === 'current' ? 'current' : COPY.data.notStarted
              }`}
              onClick={() => onStepClick?.(index)}
            >
              {status === 'done' ? (
                <Check size={14} strokeWidth={2.4} aria-hidden="true" />
              ) : (
                index + 1
              )}
            </button>
            <span className="stepper__label">{step.label}</span>
          </li>
        );
      })}
    </ol>
  );
}

export interface CardProps {
  title?: string;
  help?: string;
  children: ReactNode;
  actions?: ReactNode;
  className?: string;
}

export function Card({ title, help, children, actions, className = '' }: CardProps) {
  return (
    <section className={`card ${className}`.trim()}>
      {title || actions ? (
        <header className="card__header">
          <div>
            {title ? <h2 className="card__title">{title}</h2> : null}
            {help ? <p className="card__help">{help}</p> : null}
          </div>
          {actions ? <div className="card__actions">{actions}</div> : null}
        </header>
      ) : null}
      {children}
    </section>
  );
}

export interface ChipProps {
  label: string;
  selected?: boolean;
  editing?: boolean;
  onClick?: () => void;
  onDoubleClick?: () => void;
  onEdit?: (value: string) => void;
  onCancel?: () => void;
  title?: string;
}

export function Chip({
  label,
  selected,
  editing,
  onClick,
  onDoubleClick,
  onEdit,
  onCancel,
  title,
}: ChipProps) {
  const [value, setValue] = useState(label);
  if (editing) {
    return (
      <span className="chip chip--editing">
        <input
          className="chip__input"
          aria-label={COPY.ui.editWord}
          value={value}
          autoFocus
          onChange={(event) => setValue(event.target.value)}
          onBlur={() => onEdit?.(value)}
          onKeyDown={(event) => {
            if (event.key === 'Enter') onEdit?.(value);
            if (event.key === 'Escape') {
              event.preventDefault();
              setValue(label);
              onCancel?.();
            }
          }}
        />
      </span>
    );
  }
  return (
    <button
      type="button"
      className={`chip ${selected ? 'chip--selected' : ''}`.trim()}
      aria-pressed={selected}
      title={title}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
    >
      {label}
    </button>
  );
}

export interface ProgressProps {
  value?: number;
  indeterminate?: boolean;
  label: string;
  etaMs?: number;
}

export function Progress({ value = 0, indeterminate, label, etaMs }: ProgressProps) {
  const clamped = Math.min(100, Math.max(0, value));
  return (
    <div className="progress">
      <div className="progress__row">
        <span className="progress__label">{label}</span>
        <span className="progress__value">
          {indeterminate ? COPY.data.working : `${Math.round(clamped)}%`}
          {etaMs !== undefined ? ` · ${Math.max(0, Math.round(etaMs / 1000))} s left` : ''}
        </span>
      </div>
      <div
        className={`progress__bar ${indeterminate ? 'progress__bar--indeterminate' : ''}`.trim()}
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={indeterminate ? undefined : Math.round(clamped)}
      >
        {indeterminate ? (
          <span className="progress__segment" />
        ) : (
          <span className="progress__fill" style={{ width: `${clamped}%` }} />
        )}
      </div>
    </div>
  );
}

const MIN_DB = -120;

function dbToY(db: number, height: number): number {
  const ratio = (0 - db) / 120;
  return Math.max(0, Math.min(height, ratio * height));
}

function yToDb(y: number, height: number): number {
  return Math.max(MIN_DB, Math.min(0, Math.round((-y / height) * 120)));
}

export interface WaveformViewProps {
  durationMs: number;
  peaks: WavePeak[];
  remove?: Range[];
  margins?: Range[];
  thresholdDb: number;
  autoThreshold: boolean;
  onThresholdChange: (db: number) => void;
  playheadMs?: number;
  label?: string;
  onSeek?: (ms: number) => void;
}

const WIDTH = 1000;
const HEIGHT = 160;

export function WaveformView({
  durationMs,
  peaks,
  remove = [],
  margins = [],
  thresholdDb,
  autoThreshold,
  onThresholdChange,
  playheadMs,
  label = 'Waveform',
  onSeek,
}: WaveformViewProps) {
  const id = useId();
  const [zoom, setZoom] = useState(1);
  const container = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const duration = Math.max(1, durationMs);

  const x = (ms: number) => (ms / duration) * WIDTH;
  const lineY = dbToY(thresholdDb, HEIGHT);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = event.shiftKey ? 5 : 1;
    if (event.key === 'ArrowUp' || event.key === 'ArrowRight') {
      event.preventDefault();
      onThresholdChange(Math.min(0, thresholdDb + step));
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowLeft') {
      event.preventDefault();
      onThresholdChange(Math.max(MIN_DB, thresholdDb - step));
    } else if (event.key === 'Home') {
      event.preventDefault();
      onThresholdChange(MIN_DB);
    } else if (event.key === 'End') {
      event.preventDefault();
      onThresholdChange(0);
    } else if (event.key === 'PageUp') {
      event.preventDefault();
      onThresholdChange(Math.min(0, thresholdDb + 10));
    } else if (event.key === 'PageDown') {
      event.preventDefault();
      onThresholdChange(Math.max(MIN_DB, thresholdDb - 10));
    }
  };

  return (
    <div className="waveform" aria-label={label} role="group">
      <div className="waveform__toolbar">
        <span className="waveform__hint">
          {autoThreshold ? COPY.ui.automaticThreshold : COPY.ui.manualThreshold}
        </span>
        <label className="waveform__zoom" htmlFor={`${id}-zoom`}>
          {COPY.ui.zoom}
          <input
            id={`${id}-zoom`}
            type="range"
            min={1}
            max={8}
            step={1}
            value={zoom}
            onChange={(event) => setZoom(Number(event.target.value))}
          />
        </label>
      </div>
      <div className="waveform__scroll">
        <div
          className="waveform__canvas"
          ref={container}
          data-testid="waveform"
          style={{ width: `${zoom * 100}%` }}
          onPointerDown={(event) => {
            if ((event.target as HTMLElement).dataset.role === 'threshold') return;
            const node = container.current;
            if (!node || !onSeek) return;
            const rect = node.getBoundingClientRect();
            const ratio = Math.max(0, Math.min(1, (event.clientX - rect.left) / rect.width));
            onSeek(ratio * duration);
          }}
        >
          <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">            <rect className="waveform__background" x={0} y={0} width={WIDTH} height={HEIGHT} />
            {margins.map((range, index) => (
              <rect
                key={`margin-${index}`}
                className="waveform__margin"
                x={x(range.startMs)}
                y={0}
                width={Math.max(0, x(range.endMs) - x(range.startMs))}
                height={HEIGHT}
              />
            ))}
            {remove.map((range, index) => (
              <rect
                key={`silence-${index}`}
                className="waveform__silence"
                x={x(range.startMs)}
                y={0}
                width={Math.max(0, x(range.endMs) - x(range.startMs))}
                height={HEIGHT}
              />
            ))}
            {peaks.map((peak) => {
              const mid = HEIGHT / 2;
              const top = mid - Math.abs(peak.max) * mid * 0.92;
              const bottom = mid + Math.abs(peak.min) * mid * 0.92;
              return (
                <line
                  key={`peak-${peak.startMs}`}
                  className="waveform__peak"
                  x1={x(peak.startMs)}
                  x2={x(peak.startMs)}
                  y1={top}
                  y2={bottom}
                />
              );
            })}
            {playheadMs !== undefined ? (
              <line
                className="waveform__playhead"
                x1={x(playheadMs)}
                x2={x(playheadMs)}
                y1={0}
                y2={HEIGHT}
              />
            ) : null}
            <line
              className="waveform__threshold"
              x1={0}
              x2={WIDTH}
              y1={lineY}
              y2={lineY}
            />
          </svg>
          <div className="waveform__axis" aria-hidden="true">
            {[0, -20, -40, -60, -80, -100, -120].map((db) => (
              <span
                key={db}
                style={{ top: `${(dbToY(db, HEIGHT) / HEIGHT) * 100}%` }}
              >
                {db}
              </span>
            ))}
          </div>
          <div
            className="waveform__threshold-hit"
            data-role="threshold"
            role="slider"
            tabIndex={0}
            aria-label={COPY.ui.silenceThreshold}
            aria-orientation="vertical"
            aria-valuemin={MIN_DB}
            aria-valuemax={0}
            aria-valuenow={thresholdDb}
            aria-valuetext={`${thresholdDb} dB`}
            style={{ top: `${(lineY / HEIGHT) * 100}%` }}
            onKeyDown={onKeyDown}
            onPointerDown={(event) => {
              dragging.current = true;
              event.currentTarget.setPointerCapture(event.pointerId);
              const node = container.current;
              if (!node) return;
              const rect = node.getBoundingClientRect();
              onThresholdChange(yToDb(event.clientY - rect.top, HEIGHT));
            }}
            onPointerMove={(event) => {
              if (!dragging.current) return;
              const node = container.current;
              if (!node) return;
              const rect = node.getBoundingClientRect();
              onThresholdChange(yToDb(event.clientY - rect.top, HEIGHT));
            }}
            onPointerUp={(event) => {
              dragging.current = false;
              event.currentTarget.releasePointerCapture(event.pointerId);
            }}
          />
        </div>
      </div>
    </div>
  );
}

export interface RangeStripProps {
  durationMs: number;
  range: Range | null;
  playheadMs?: number;
}

export function RangeStrip({ durationMs, range, playheadMs }: RangeStripProps) {
  const duration = Math.max(1, durationMs);
  const left = range ? (range.startMs / duration) * 100 : 0;
  const width = range ? ((range.endMs - range.startMs) / duration) * 100 : 0;
  return (
    <div
      className="range-strip"
      role="img"
      aria-label={
        range
          ? `Selected range ${Math.round(range.startMs / 1000)} to ${Math.round(
              range.endMs / 1000,
            )} seconds`
          : COPY.data.noRangeSelected
      }
    >
      <span className="range-strip__track" />
      {range ? (
        <span
          className="range-strip__selection"
          style={{ left: `${left}%`, width: `${Math.max(0.5, width)}%` }}
        />
      ) : null}
      {playheadMs !== undefined ? (
        <span
          className="range-strip__playhead"
          style={{ left: `${(playheadMs / duration) * 100}%` }}
        />
      ) : null}
    </div>
  );
}

export interface TrackRowProps {
  name: string;
  checked?: boolean;
  onCheckedChange?: (checked: boolean) => void;
  mode?: TrackModeChoice;
  kind?: 'video' | 'audio';
  onModeChange?: (mode: TrackModeChoice) => void;
  locked?: boolean;
  seed?: number;
  affected?: boolean;
}

export function TrackRow({
  name,
  checked = false,
  onCheckedChange,
  mode,
  kind = 'audio',
  onModeChange,
  locked = false,
  seed = 1,
  affected = true,
}: TrackRowProps) {
  const bars = Array.from({ length: 48 }, (_, index) => {
    const wave = Math.abs(Math.sin((index + seed) * 0.73)) * 0.7 + 0.12;
    return Math.round(wave * 100) / 100;
  });
  const activeMode = locked ? 'untouched' : mode ?? (checked ? 'analyse' : 'untouched');
  const options =
    kind === 'video'
      ? [
          { value: 'follow' as const, label: COPY.silences.modeFollow },
          { value: 'untouched' as const, label: COPY.silences.modeLeaveUntouched },
        ]
      : [
          { value: 'analyse' as const, label: COPY.silences.modeAnalyse },
          { value: 'follow' as const, label: COPY.silences.modeFollow },
          { value: 'untouched' as const, label: COPY.silences.modeLeaveUntouched },
        ];
  const activeIncluded = activeMode === 'analyse' || activeMode === 'follow';
  return (
    <div className={`track-row ${locked ? 'track-row--locked' : ''}`.trim()}>
      {onModeChange ? (
        <SegmentedControl<TrackModeChoice>
          label={COPY.silences.trackModeFor.replace('{name}', name)}
          options={options}
          value={activeMode}
          onChange={onModeChange}
          disabled={locked}
        />
      ) : (
        <input
          type="checkbox"
          className="track-row__check"
          aria-label={`Include ${name}`}
          checked={checked}
          onChange={(event) => onCheckedChange?.(event.target.checked)}
        />
      )}
      <span className="track-row__name">{name}</span>
      <span className="track-row__wave" aria-hidden="true">
        {bars.map((height, index) => (
          <span
            key={index}
            className={`track-row__bar ${affected && activeIncluded ? 'is-affected' : ''}`.trim()}
            style={{ height: `${height * 100}%` }}
          />
        ))}
      </span>
      {locked ? (
        <span className="track-row__lock" title={COPY.ui.lockedTrack}>
          <Lock size={14} strokeWidth={1.75} aria-hidden="true" />
          <span className="track-row__lock-text">{COPY.ui.locked}</span>
        </span>
      ) : null}
    </div>
  );
}

export interface TabsProps {
  tabs: Array<{ id: string; label: string }>;
  active: string;
  onChange: (id: string) => void;
}

export function Tabs({ tabs, active, onChange }: TabsProps) {
  const items = useRef<Array<HTMLButtonElement | null>>([]);
  const select = (index: number) => {
    onChange(tabs[index].id);
    items.current[index]?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = tabs.findIndex((tab) => tab.id === active);
    if (event.key === 'ArrowRight') {
      event.preventDefault();
      select((index + 1) % tabs.length);
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault();
      select((index - 1 + tabs.length) % tabs.length);
    } else if (event.key === 'Home') {
      event.preventDefault();
      select(0);
    } else if (event.key === 'End') {
      event.preventDefault();
      select(tabs.length - 1);
    }
  };
  return (
    <div className="tabs" role="tablist" onKeyDown={onKeyDown}>
      {tabs.map((tab, index) => (
        <button
          key={tab.id}
          ref={(node) => {
            items.current[index] = node;
          }}
          type="button"
          role="tab"
          id={`tab-${tab.id}`}
          aria-selected={tab.id === active}
          aria-controls={`panel-${tab.id}`}
          tabIndex={tab.id === active ? 0 : -1}
          className={`tabs__tab ${tab.id === active ? 'is-active' : ''}`.trim()}
          onClick={() => onChange(tab.id)}
        >
          {tab.label}
        </button>
      ))}
    </div>
  );
}

export interface MenuItem {
  id: string;
  label: string;
  onSelect: () => void;
  disabled?: boolean;
  icon?: ReactNode;
}

export function Menu({ label, items }: { label: string; items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="menu">
      <button
        type="button"
        className="btn btn--secondary"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
      >
        {label}
      </button>
      {open ? (
        <ul className="menu__list" role="menu" aria-label={label}>
          {items.map((item) => (
            <li key={item.id} role="none">
              <button
                type="button"
                role="menuitem"
                className="menu__item"
                disabled={item.disabled}
                onClick={() => {
                  setOpen(false);
                  item.onSelect();
                }}
              >
                {item.icon}
                {item.label}
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

export interface ContextMenuProps {
  label: string;
  items: MenuItem[];
  children: ReactNode;
}

export function ContextMenu({ label, items, children }: ContextMenuProps) {
  const [position, setPosition] = useState<{ x: number; y: number } | null>(null);
  const trigger = useRef<HTMLElement | null>(null);
  const list = useRef<HTMLUListElement | null>(null);

  useEffect(() => {
    if (!position) return;
    const first = list.current?.querySelector<HTMLButtonElement>('button:not([disabled])');
    first?.focus();
  }, [position]);

  const open = (x: number, y: number, target: HTMLElement | null) => {
    trigger.current = target ?? (document.activeElement as HTMLElement | null);
    setPosition({ x, y });
  };
  const close = (restore = true) => {
    setPosition(null);
    if (restore) trigger.current?.focus();
  };
  const move = (direction: 1 | -1) => {
    const enabled = Array.from(
      list.current?.querySelectorAll<HTMLButtonElement>('button:not([disabled])') ?? [],
    );
    if (enabled.length === 0) return;
    const index = enabled.indexOf(document.activeElement as HTMLButtonElement);
    const next = (index + direction + enabled.length) % enabled.length;
    enabled[next].focus();
  };

  return (
    <div
      className="context-menu"
      onContextMenu={(event) => {
        event.preventDefault();
        const target = (event.target as HTMLElement).closest('button');
        open(event.clientX, event.clientY, target);
      }}
      onKeyDown={(event) => {
        if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
          event.preventDefault();
          const target = (event.target as HTMLElement).closest('button');
          const rect = (target ?? (event.target as HTMLElement)).getBoundingClientRect();
          open(rect.left, rect.bottom, target);
        }
      }}
    >
      {children}
      {position ? (
        <ul
          ref={list}
          className="menu__list context-menu__list"
          role="menu"
          aria-label={label}
          style={{ left: position.x, top: position.y }}
          onKeyDown={(event) => {
            if (event.key === 'ArrowDown') {
              event.preventDefault();
              move(1);
            } else if (event.key === 'ArrowUp') {
              event.preventDefault();
              move(-1);
            } else if (event.key === 'Home') {
              event.preventDefault();
              list.current?.querySelector<HTMLButtonElement>('button:not([disabled])')?.focus();
            } else if (event.key === 'End') {
              event.preventDefault();
              const enabled = Array.from(
                list.current?.querySelectorAll<HTMLButtonElement>('button:not([disabled])') ?? [],
              );
              enabled[enabled.length - 1]?.focus();
            } else if (event.key === 'Escape') {
              event.preventDefault();
              event.stopPropagation();
              close();
            } else if (event.key === 'Tab') {
              close(false);
            }
          }}
        >
          {items.map((item) => (
            <li key={item.id} role="none">
              <button
                type="button"
                role="menuitem"
                className="menu__item"
                disabled={item.disabled}
                onClick={() => {
                  close();
                  item.onSelect();
                }}
              >
                {item.icon}
                {item.label}
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
