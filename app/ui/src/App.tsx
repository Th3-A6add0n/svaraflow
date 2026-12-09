import { useEffect, useState } from 'react';
import {
  ArrowLeft,
  Captions,
  Minus,
  Pin,
  PinOff,
  Settings as SettingsIcon,
  X,
  AudioLines,
} from 'lucide-react';

import { AppProvider, useApp } from './app-context';
import { Logo, Wordmark } from './Brand';
import { hasTauri } from './bridge';

function useWindowControls() {
  const [pinned, setPinned] = useState(false);

  const togglePin = async () => {
    const next = !pinned;
    setPinned(next);
    if (hasTauri()) {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().setAlwaysOnTop(next);
    }
  };

  const minimise = async () => {
    if (hasTauri()) {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().minimize();
    }
  };

  const close = async () => {
    if (hasTauri()) {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      await getCurrentWindow().close();
    }
  };

  return { pinned, togglePin, minimise, close };
}

function HostBadge() {
  const { hostConnection } = useApp();
  const connected = hostConnection.connected;
  const host = hostConnection.host;
  return (
    <div
      className={`host-badge ${connected ? 'host-badge--on' : 'host-badge--off'}`}
      title={
        connected
          ? `Connected to ${host?.name} ${host?.version}`
          : 'No host connected'
      }
    >
      <span className="host-badge__dot" aria-hidden="true" />
      <span className="host-badge__name">{host?.name ?? 'No host'}</span>
      {host?.version ? (
        <span className="host-badge__version">{host.version}</span>
      ) : null}
      <span className="sr-only">
        {connected ? 'Bridge connected' : 'Bridge disconnected'}
      </span>
    </div>
  );
}

function TitleBar() {
  const { canGoBack, back, navigate, hosts, hostConnection } = useApp();
  const { pinned, togglePin, minimise, close } = useWindowControls();
  return (
    <header className="titlebar">
      <div className="titlebar__left">
        <button
          type="button"
          className="icon-button"
          aria-label="Settings"
          title="Settings"
          onClick={() => navigate('settings')}
        >
          <SettingsIcon size={20} strokeWidth={1.75} />
        </button>
        {canGoBack ? (
          <button
            type="button"
            className="icon-button"
            aria-label="Back"
            title="Back"
            onClick={back}
          >
            <ArrowLeft size={20} strokeWidth={1.75} />
          </button>
        ) : null}
        <Logo size={32} className="titlebar__logo" />
        <Wordmark className="titlebar__wordmark" />
      </div>
      <div className="titlebar__center">
        <HostBadge />
        {hosts.length > 1 ? (
          <span className="titlebar__host-count" title="Other detected hosts">
            {hostConnection.connected ? `${hosts.length} hosts found` : ''}
          </span>
        ) : null}
      </div>
      <div className="titlebar__right">
        <button
          type="button"
          className="icon-button"
          aria-label={pinned ? 'Unpin window' : 'Keep window on top'}
          title={pinned ? 'Unpin window' : 'Keep window on top'}
          aria-pressed={pinned}
          onClick={() => void togglePin()}
        >
          {pinned ? (
            <PinOff size={18} strokeWidth={1.75} />
          ) : (
            <Pin size={18} strokeWidth={1.75} />
          )}
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="Minimise"
          title="Minimise"
          onClick={() => void minimise()}
        >
          <Minus size={18} strokeWidth={1.75} />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="Close"
          title="Close"
          onClick={() => void close()}
        >
          <X size={18} strokeWidth={1.75} />
        </button>
      </div>
    </header>
  );
}

function Toast() {
  const { toast, dismissToast } = useApp();
  if (!toast) return null;
  return (
    <div className={`toast toast--${toast.kind}`} role="status">
      <span>{toast.message}</span>
      <button
        type="button"
        className="toast__close"
        aria-label="Dismiss notification"
        onClick={dismissToast}
      >
        <X size={16} strokeWidth={1.75} />
      </button>
    </div>
  );
}

function HomePlaceholder() {
  const { navigate, notify, sequence } = useApp();
  return (
    <main className="content">
      <section className="home-hero">
        <Logo size={96} className="home-hero__logo" />
        <div>
          <h1 className="page-title">What are we fixing today?</h1>
          <p className="page-subtitle">
            Work directly on {sequence?.name ? `“${sequence.name}”` : 'your timeline'}.
            Everything runs on this machine.
          </p>
        </div>
      </section>
      <div className="home-cards">
        <button
          type="button"
          className="home-card"
          onClick={() => navigate('silences-sections')}
        >
          <span className="home-card__icon">
            <AudioLines size={28} strokeWidth={1.75} />
          </span>
          <span className="home-card__title">Silences</span>
          <span className="home-card__copy">
            Remove quiet gaps and keep the conversation moving.
          </span>
          <span className="home-card__action">Open Silences</span>
        </button>
        <button
          type="button"
          className="home-card"
          onClick={() => navigate('captions-sections')}
        >
          <span className="home-card__icon">
            <Captions size={28} strokeWidth={1.75} />
          </span>
          <span className="home-card__title">Captions</span>
          <span className="home-card__copy">
            Word-by-word captions in the rhythm of the speaker.
          </span>
          <span className="home-card__action">Open Captions</span>
        </button>
      </div>
      <div className="home-foot">
        <button
          type="button"
          className="text-button"
          onClick={() => {
            notify('The first-run wizard arrives with the next milestone.', 'info');
          }}
        >
          Run the first-run setup again
        </button>
      </div>
    </main>
  );
}

function Placeholder({ title }: { title: string }) {
  return (
    <main className="content">
      <h1 className="page-title">{title}</h1>
      <p className="page-subtitle">This screen arrives with the next milestone.</p>
    </main>
  );
}

function ScreenHost() {
  const { screen } = useApp();
  switch (screen) {
    case 'home':
      return <HomePlaceholder />;
    case 'settings':
      return <Placeholder title="Settings" />;
    case 'first-run':
      return <Placeholder title="Welcome" />;
    case 'packs':
      return <Placeholder title="Language packs" />;
    case 'silences-sections':
      return <Placeholder title="Silences · Sections" />;
    case 'silences-settings':
      return <Placeholder title="Silences · Settings" />;
    case 'silences-run':
      return <Placeholder title="Silences · Run" />;
    case 'captions-sections':
      return <Placeholder title="Captions · Sections" />;
    case 'captions-language':
      return <Placeholder title="Captions · Language" />;
    case 'captions-transcribing':
      return <Placeholder title="Captions · Transcribing" />;
    case 'captions-settings':
      return <Placeholder title="Captions · Settings" />;
    case 'gallery':
      return <Placeholder title="Component gallery" />;
    default:
      return <HomePlaceholder />;
  }
}

function Shell() {
  const { reduceMotion } = useApp();
  useEffect(() => {
    document.documentElement.dataset.reduceMotion = reduceMotion ? 'true' : 'false';
  }, [reduceMotion]);
  return (
    <div className="app-shell">
      <TitleBar />
      <div className="app-body">
        <ScreenHost />
      </div>
      <Toast />
      <span className="app-version" aria-hidden="true">
        v0.1
      </span>
    </div>
  );
}

export default function App() {
  return (
    <AppProvider>
      <Shell />
    </AppProvider>
  );
}
