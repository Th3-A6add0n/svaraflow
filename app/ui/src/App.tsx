import { useEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  Minus,
  Pin,
  PinOff,
  Settings as SettingsIcon,
  X,
} from 'lucide-react';

import { invoke } from '@tauri-apps/api/core';
import { AppProvider, useApp } from './app-context';
import { Logo, Wordmark } from './Brand';
import { hasTauri } from './bridge';
import { COPY } from './strings';
import { ToastHost } from './ToastHost';
import { FirstRun } from './screens/FirstRun';
import { Home } from './screens/Home';
import { Packs } from './screens/Packs';
import { Settings } from './screens/Settings';
import { Silences } from './screens/Silences';
import { Captions } from './screens/Captions';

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
          ? `${COPY.app.connectedTo} ${host?.name} ${host?.version}`
          : COPY.app.noHostConnected
      }
    >
      <span className="host-badge__dot" aria-hidden="true" />
      <span className="host-badge__name">{host?.name ?? COPY.app.noHost}</span>
      {host?.version ? (
        <span className="host-badge__version">{host.version}</span>
      ) : null}
      <span className="sr-only">
        {connected ? COPY.app.bridgeConnected : COPY.app.bridgeDisconnected}
      </span>
    </div>
  );
}

function TitleBar() {
  const { canGoBack, back, navigate, hosts, hostConnection } = useApp();
  const { pinned, togglePin, minimise, close } = useWindowControls();
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar__left" data-tauri-drag-region>
        <button
          type="button"
          className="icon-button"
          aria-label={COPY.app.settings}
          title={COPY.app.settings}
          onClick={() => navigate('settings')}
        >
          <SettingsIcon size={20} strokeWidth={1.75} />
        </button>
        {canGoBack ? (
          <button
            type="button"
            className="icon-button"
            aria-label={COPY.app.back}
            title={COPY.app.back}
            onClick={back}
          >
            <ArrowLeft size={20} strokeWidth={1.75} />
          </button>
        ) : null}
        <Logo size={32} className="titlebar__logo" />
        <Wordmark className="titlebar__wordmark" />
      </div>
      <div className="titlebar__center" data-tauri-drag-region>
        <HostBadge />
        {hosts.length > 1 ? (
          <span className="titlebar__host-count" title={COPY.app.otherHosts}>
            {hostConnection.connected ? `${hosts.length} ${COPY.app.hostsFound}` : ''}
          </span>
        ) : null}
      </div>
      <div className="titlebar__right" data-tauri-drag-region>
        <button
          type="button"
          className="icon-button"
          aria-label={pinned ? COPY.app.unpinWindow : COPY.app.keepOnTop}
          title={pinned ? COPY.app.unpinWindow : COPY.app.keepOnTop}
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
          aria-label={COPY.app.minimise}
          title={COPY.app.minimise}
          onClick={() => void minimise()}
        >
          <Minus size={18} strokeWidth={1.75} />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label={COPY.app.close}
          title={COPY.app.close}
          onClick={() => void close()}
        >
          <X size={18} strokeWidth={1.75} />
        </button>
      </div>
    </header>
  );
}

function Placeholder({ title }: { title: string }) {
  return (
    <main className="content">
      <h1 className="page-title">{title}</h1>
      <p className="page-subtitle">{COPY.app.nextMilestone}</p>
    </main>
  );
}

function ScreenHost() {
  const { screen } = useApp();
  switch (screen) {
    case 'home':
      return <Home />;
    case 'settings':
      return <Settings />;
    case 'first-run':
      return <FirstRun />;
    case 'packs':
      return <Packs />;
    case 'silences-sections':
      return <Silences step="sections" />;
    case 'silences-settings':
      return <Silences step="settings" />;
    case 'silences-run':
      return <Silences step="settings" />;
    case 'captions-sections':
      return <Captions step="sections" />;
    case 'captions-language':
      return <Captions step="language" />;
    case 'captions-transcribing':
      return <Captions step="transcribing" />;
    case 'captions-settings':
      return <Captions step="settings" />;
    case 'gallery':
      return <Placeholder title={COPY.app.gallery} />;
    default:
      return <Home />;
  }
}

function Shell() {
  const { reduceMotion, settingsLoad } = useApp();
  const markedInteractive = useRef(false);
  useEffect(() => {
    document.documentElement.dataset.reduceMotion = reduceMotion ? 'true' : 'false';
  }, [reduceMotion]);
  useEffect(() => {
    if (!settingsLoad || markedInteractive.current || !hasTauri()) return;
    markedInteractive.current = true;
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        void invoke('startup_ready');
      });
    });
  }, [settingsLoad]);
  return (
    <div className="app-shell">
      <TitleBar />
      <div className="app-body">
        <ScreenHost />
      </div>
      <ToastHost />
      <span className="app-version" aria-hidden="true">
        {COPY.app.version}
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
