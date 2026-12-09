import {
  useEffect,
  useId,
  useRef,
  useState,
  type ChangeEvent,
  type KeyboardEvent,
} from 'react';
import { ChevronDown, Search } from 'lucide-react';

export interface ToggleProps {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  help?: string;
}

export function Toggle({ label, checked, onChange, disabled, help }: ToggleProps) {
  const id = useId();
  return (
    <div className={`toggle ${disabled ? 'toggle--disabled' : ''}`.trim()}>
      <label htmlFor={id} className="toggle__label">
        {label}
      </label>
      <input
        id={id}
        className="toggle__input"
        type="checkbox"
        role="switch"
        checked={checked}
        disabled={disabled}
        aria-describedby={help ? `${id}-help` : undefined}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="toggle__track" aria-hidden="true">
        <span className="toggle__thumb" />
      </span>
      {help ? (
        <span id={`${id}-help`} className="field__help">
          {help}
        </span>
      ) : null}
    </div>
  );
}

export interface SliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  onChange: (value: number) => void;
  disabled?: boolean;
}

export function Slider({
  label,
  value,
  min,
  max,
  step = 1,
  unit,
  onChange,
  disabled,
}: SliderProps) {
  const id = useId();
  return (
    <div className="slider">
      <label className="field__label" htmlFor={id}>
        {label}
      </label>
      <div className="slider__row">
        <input
          id={id}
          className="slider__input"
          type="range"
          min={min}
          max={max}
          step={step}
          value={value}
          disabled={disabled}
          aria-valuetext={unit ? `${value} ${unit}` : String(value)}
          onChange={(event) => onChange(Number(event.target.value))}
          onKeyDown={(event) => {
            if (event.key === 'ArrowRight' || event.key === 'ArrowUp') {
              event.preventDefault();
              onChange(Math.min(max, value + step));
            } else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') {
              event.preventDefault();
              onChange(Math.max(min, value - step));
            }
          }}
        />
        <output className="slider__value" htmlFor={id}>
          {value}
          {unit ? <span className="slider__unit">{unit}</span> : null}
        </output>
      </div>
    </div>
  );
}

export interface NumberFieldProps {
  label: string;
  value: number;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  onValueChange: (value: number) => void;
  disabled?: boolean;
  error?: string;
  help?: string;
}

export function NumberField({
  label,
  value,
  min,
  max,
  step = 1,
  unit,
  onValueChange,
  disabled,
  error,
  help,
}: NumberFieldProps) {
  const id = useId();
  const [text, setText] = useState(String(value));
  const [localError, setLocalError] = useState<string | null>(null);

  useEffect(() => {
    setText(String(value));
  }, [value]);

  const commit = () => {
    const parsed = Number(text);
    if (text.trim() === '' || !Number.isFinite(parsed)) {
      setLocalError('Enter a number');
      setText(String(value));
      return;
    }
    const clamped = Math.min(max ?? Infinity, Math.max(min ?? -Infinity, parsed));
    if (clamped !== parsed) {
      setLocalError(
        `Use a value between ${min ?? '−∞'} and ${max ?? '∞'}`,
      );
    } else {
      setLocalError(null);
    }
    setText(String(clamped));
    if (clamped !== value) {
      onValueChange(clamped);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
      event.preventDefault();
      const direction = event.key === 'ArrowUp' ? 1 : -1;
      const next = Math.min(
        max ?? Infinity,
        Math.max(min ?? -Infinity, Number((value + direction * step).toFixed(6))),
      );
      setLocalError(null);
      setText(String(next));
      onValueChange(next);
    }
  };

  const shownError = error ?? localError;
  return (
    <div className={`field ${shownError ? 'field--error' : ''}`.trim()}>
      <label className="field__label" htmlFor={id}>
        {label}
      </label>
      <div className={`field__control ${unit ? 'field__control--unit' : ''}`.trim()}>
        <input
          id={id}
          className="field__input"
          type="number"
          inputMode="numeric"
          value={text}
          min={min}
          max={max}
          step={step}
          disabled={disabled}
          aria-invalid={shownError ? true : undefined}
          aria-describedby={shownError ? `${id}-error` : help ? `${id}-help` : undefined}
          onChange={(event: ChangeEvent<HTMLInputElement>) => setText(event.target.value)}
          onBlur={commit}
          onKeyDown={onKeyDown}
        />
        {unit ? <span className="field__unit">{unit}</span> : null}
      </div>
      {shownError ? (
        <span id={`${id}-error`} className="field__error" role="alert">
          {shownError}
        </span>
      ) : help ? (
        <span id={`${id}-help`} className="field__help">
          {help}
        </span>
      ) : null}
    </div>
  );
}

export interface TextFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  error?: string;
  help?: string;
  disabled?: boolean;
}

export function TextField({
  label,
  value,
  onChange,
  placeholder,
  error,
  help,
  disabled,
}: TextFieldProps) {
  const id = useId();
  return (
    <div className={`field ${error ? 'field--error' : ''}`.trim()}>
      <label className="field__label" htmlFor={id}>
        {label}
      </label>
      <div className="field__control">
        <input
          id={id}
          className="field__input"
          type="text"
          value={value}
          placeholder={placeholder}
          disabled={disabled}
          aria-label={label}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? `${id}-error` : help ? `${id}-help` : undefined}
          onChange={(event) => onChange(event.target.value)}
        />
      </div>
      {error ? (
        <span id={`${id}-error`} className="field__error" role="alert">
          {error}
        </span>
      ) : help ? (
        <span id={`${id}-help`} className="field__help">
          {help}
        </span>
      ) : null}
    </div>
  );
}

export interface SelectOption {
  value: string;
  label: string;
  description?: string;
}

export interface SearchableListProps {
  label: string;
  options: SelectOption[];
  value: string | null;
  onChange: (value: string) => void;
  placeholder?: string;
  emptyText?: string;
}

export function SearchableList({
  label,
  options,
  value,
  onChange,
  placeholder = 'Search',
  emptyText = 'Nothing matches that search',
}: SearchableListProps) {
  const id = useId();
  const listId = `${id}-list`;
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const visible = options.filter((option) =>
    `${option.label} ${option.description ?? ''}`
      .toLocaleLowerCase()
      .includes(query.toLocaleLowerCase()),
  );
  const activeIndex = Math.min(active, Math.max(0, visible.length - 1));

  const choose = (index: number) => {
    const option = visible[index];
    if (option) {
      onChange(option.value);
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActive((current) => Math.min(visible.length - 1, current + 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((current) => Math.max(0, current - 1));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      choose(activeIndex);
    } else if (event.key === 'Home') {
      setActive(0);
    } else if (event.key === 'End') {
      setActive(Math.max(0, visible.length - 1));
    }
  };

  return (
    <div className="search-list">
      <label className="field__label" htmlFor={id}>
        {label}
      </label>
      <div className="field__control field__control--search">
        <Search size={16} strokeWidth={1.75} aria-hidden="true" />
        <input
          id={id}
          ref={inputRef}
          className="field__input"
          type="search"
          role="combobox"
          aria-expanded="true"
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={
            visible[activeIndex] ? `${id}-option-${visible[activeIndex].value}` : undefined
          }
          placeholder={placeholder}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
        />
      </div>
      <ul className="search-list__options" id={listId} role="listbox" aria-label={label}>
        {visible.length === 0 ? (
          <li className="search-list__empty">{emptyText}</li>
        ) : (
          visible.map((option, index) => (
            <li key={option.value}>
              <button
                type="button"
                id={`${id}-option-${option.value}`}
                role="option"
                aria-selected={value === option.value}
                className={`search-list__option ${
                  index === activeIndex ? 'is-active' : ''
                }`.trim()}
                onMouseEnter={() => setActive(index)}
                onClick={() => choose(index)}
              >
                <span className="search-list__name">{option.label}</span>
                {option.description ? (
                  <span className="search-list__description">{option.description}</span>
                ) : null}
              </button>
            </li>
          ))
        )}
      </ul>
    </div>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
}

export interface SegmentedControlProps<T extends string> {
  label: string;
  options: SegmentOption<T>[];
  value: T | null;
  onChange: (value: T) => void;
  disabled?: boolean;
}

export function SegmentedControl<T extends string>({
  label,
  options,
  value,
  onChange,
  disabled,
}: SegmentedControlProps<T>) {
  const items = useRef<Array<HTMLButtonElement | null>>([]);
  const select = (index: number) => {
    onChange(options[index].value);
    items.current[index]?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = options.findIndex((option) => option.value === value);
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      event.preventDefault();
      select(index < 0 ? 0 : (index + 1) % options.length);
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      event.preventDefault();
      select(index < 0 ? options.length - 1 : (index - 1 + options.length) % options.length);
    } else if (event.key === 'Home') {
      event.preventDefault();
      select(0);
    } else if (event.key === 'End') {
      event.preventDefault();
      select(options.length - 1);
    }
  };
  return (
    <div
      className="segmented"
      role="radiogroup"
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      {options.map((option, index) => (
        <button
          key={option.value}
          ref={(node) => {
            items.current[index] = node;
          }}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          tabIndex={option.value === value ? 0 : value === null && index === 0 ? 0 : -1}
          disabled={disabled}
          className={`segmented__item ${
            option.value === value ? 'is-selected' : ''
          }`.trim()}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export interface SelectProps {
  label: string;
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
  disabled?: boolean;
}

export function Select({ label, value, options, onChange, disabled }: SelectProps) {
  const id = useId();
  return (
    <div className="field">
      <label className="field__label" htmlFor={id}>
        {label}
      </label>
      <div className="field__control field__control--select">
        <select
          id={id}
          className="field__input field__input--select"
          value={value}
          disabled={disabled}
          onChange={(event) => onChange(event.target.value)}
        >
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
        <ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
      </div>
    </div>
  );
}
