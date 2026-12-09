import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from 'lucide-react';

import { COPY } from '../strings';

export interface ModalProps {
  open: boolean;
  title: string;
  children: ReactNode;
  footer?: ReactNode;
  onRequestClose: () => void;
  width?: 'small' | 'medium' | 'large';
}

function focusable(container: HTMLElement): HTMLElement[] {
  return Array.from(
    container.querySelectorAll<HTMLElement>(
      'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])',
    ),
  );
}

export function Modal({
  open,
  title,
  children,
  footer,
  onRequestClose,
  width = 'medium',
}: ModalProps) {
  const id = useId();
  const panel = useRef<HTMLDivElement>(null);
  const previous = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) return;
    previous.current = document.activeElement as HTMLElement | null;
    const node = panel.current;
    const first = node ? focusable(node)[0] : null;
    first?.focus();
    return () => {
      previous.current?.focus();
    };
  }, [open]);

  if (!open) return null;

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape') {
      event.stopPropagation();
      onRequestClose();
      return;
    }
    if (event.key !== 'Tab') return;
    const node = panel.current;
    if (!node) return;
    const items = focusable(node);
    if (items.length === 0) {
      event.preventDefault();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    } else if (event.shiftKey && active === first) {
      event.preventDefault();
      last.focus();
    }
  };

  return (
    <div
      className="modal-scrim"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onRequestClose();
      }}
    >
      <div
        className={`modal modal--${width}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby={`${id}-title`}
        ref={panel}
        onKeyDown={onKeyDown}
      >
        <header className="modal__header">
          <h2 id={`${id}-title`} className="modal__title">
            {title}
          </h2>
          <button
            type="button"
            className="icon-button"
            aria-label={COPY.ui.closeDialog}
            title={COPY.ui.closeDialog}
            onClick={onRequestClose}
          >
            <X size={18} strokeWidth={1.75} />
          </button>
        </header>
        <div className="modal__body">{children}</div>
        {footer ? <footer className="modal__footer">{footer}</footer> : null}
      </div>
    </div>
  );
}

export type BannerKind = 'info' | 'success' | 'warning' | 'error';

export interface BannerProps {
  kind: BannerKind;
  children: ReactNode;
  action?: ReactNode;
  title?: string;
}

const bannerIcons = {
  info: Info,
  success: CheckCircle2,
  warning: AlertTriangle,
  error: XCircle,
};

export function Banner({ kind, children, action, title }: BannerProps) {
  const Icon = bannerIcons[kind];
  return (
    <div className={`banner banner--${kind}`} role={kind === 'error' ? 'alert' : 'status'}>
      <Icon size={18} strokeWidth={1.75} aria-hidden="true" />
      <div className="banner__copy">
        {title ? <strong className="banner__title">{title}</strong> : null}
        <span>{children}</span>
      </div>
      {action ? <div className="banner__action">{action}</div> : null}
    </div>
  );
}

export type ToastKind = 'info' | 'success' | 'warning' | 'error';

export interface ToastProps {
  kind: ToastKind;
  message: string;
  onClose: () => void;
  onPauseChange?: (paused: boolean) => void;
}

export function Toast({ kind, message, onClose, onPauseChange }: ToastProps) {
  const Icon = bannerIcons[kind];
  return (
    <div
      className={`toast toast--${kind}`}
      role={kind === 'error' ? 'alert' : 'status'}
      aria-live={kind === 'error' ? 'assertive' : 'polite'}
      onMouseEnter={() => onPauseChange?.(true)}
      onMouseLeave={() => onPauseChange?.(false)}
      onFocus={() => onPauseChange?.(true)}
      onBlur={() => onPauseChange?.(false)}
    >
      <Icon size={18} strokeWidth={1.75} aria-hidden="true" />
      <span>{message}</span>
      <button
        type="button"
        className="toast__close"
        aria-label={COPY.ui.dismissNotification}
        onClick={onClose}
      >
        <X size={16} strokeWidth={1.75} />
      </button>
    </div>
  );
}

export interface TooltipProps {
  label: string;
  children: ReactNode;
  delayMs?: number;
}

export function Tooltip({ label, children, delayMs = 600 }: TooltipProps) {
  const [shown, setShown] = useState(false);
  const timer = useRef<number | null>(null);
  const id = useId();
  const show = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setShown(true), delayMs);
  };
  const hide = () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    setShown(false);
  };
  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );
  return (
    <span
      className="tooltip"
      onMouseEnter={show}
      onMouseLeave={hide}
      onFocus={show}
      onBlur={hide}
      aria-describedby={shown ? id : undefined}
    >
      {children}
      {shown ? (
        <span className="tooltip__bubble" role="tooltip" id={id}>
          {label}
        </span>
      ) : null}
    </span>
  );
}
