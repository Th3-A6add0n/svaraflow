import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';

import { bridge } from './bridge';
import type {
  DetectedHost,
  HostConnection,
  Range,
  ScopeMode,
  Screen,
  SequenceInfo,
  Settings,
  SettingsLoad,
  Transcript,
} from './types';

export type ToastKind = 'info' | 'success' | 'warning' | 'error';

export interface Toast {
  id: number;
  message: string;
  kind: ToastKind;
}

export interface CaptionDraft {
  transcript: Transcript | null;
  language: string;
  packId: string;
  sequenceId?: string;
  sequenceName?: string;
  audioPath?: string;
  backend?: 'cpu' | 'gpu';
  gpuFallback?: string;
  detectedLanguage?: string;
  languageQuestion?: boolean;
}

interface AppContextValue {
  settings: Settings | null;
  settingsLoad: SettingsLoad | null;
  saveSettings: (next: Settings) => Promise<void>;
  reloadSettings: () => Promise<void>;
  screen: Screen;
  navigate: (screen: Screen) => void;
  back: () => void;
  canGoBack: boolean;
  hosts: DetectedHost[];
  hostConnection: HostConnection;
  refreshHosts: () => Promise<void>;
  sequence: SequenceInfo | null;
  setSequence: (sequence: SequenceInfo | null) => void;
  silenceSelection: { scope: ScopeMode; trackIds: string[]; range: Range | null } | null;
  setSilenceSelection: (
    selection: { scope: ScopeMode; trackIds: string[]; range: Range | null } | null,
  ) => void;
  captionDraft: CaptionDraft | null;
  setCaptionDraft: (draft: CaptionDraft | null) => void;
  toast: Toast | null;
  notify: (message: string, kind?: ToastKind) => void;
  dismissToast: () => void;
  reduceMotion: boolean;
  setReduceMotion: (value: boolean) => void;
}

const AppContext = createContext<AppContextValue | null>(null);

export function AppProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [settingsLoad, setSettingsLoad] = useState<SettingsLoad | null>(null);
  const [screen, setScreen] = useState<Screen>('home');
  const [history, setHistory] = useState<Screen[]>([]);
  const [hosts, setHosts] = useState<DetectedHost[]>([]);
  const [hostConnection, setHostConnection] = useState<HostConnection>({
    connected: false,
    host: null,
  });
  const [sequence, setSequence] = useState<SequenceInfo | null>(null);
  const [silenceSelection, setSilenceSelection] = useState<{
    scope: ScopeMode;
    trackIds: string[];
    range: Range | null;
  } | null>(null);
  const [captionDraft, setCaptionDraft] = useState<CaptionDraft | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [reduceMotion, setReduceMotionState] = useState(false);
  const toastTimer = useRef<number | null>(null);

  const dismissToast = useCallback(() => {
    if (toastTimer.current !== null) {
      window.clearTimeout(toastTimer.current);
      toastTimer.current = null;
    }
    setToast(null);
  }, []);

  const notify = useCallback(
    (message: string, kind: ToastKind = 'info') => {
      if (toastTimer.current !== null) {
        window.clearTimeout(toastTimer.current);
      }
      const next = { id: Date.now(), message, kind };
      setToast(next);
      toastTimer.current = window.setTimeout(() => {
        setToast(null);
        toastTimer.current = null;
      }, 4000);
    },
    [],
  );

  const loadSettings = useCallback(async () => {
    const loaded = await bridge().settingsLoad();
    setSettingsLoad(loaded);
    setSettings(loaded.settings);
    setReduceMotionState(
      loaded.settings.reduceMotion ||
        window.matchMedia?.('(prefers-reduced-motion: reduce)').matches,
    );
    if (loaded.recovered) {
      notify(
        'The settings file could not be read. The previous file was kept and defaults are in use.',
        'warning',
      );
    }
  }, [notify]);

  const refreshHosts = useCallback(async () => {
    const detected = await bridge().detectHosts();
    setHosts(detected);
    const connection = await bridge().hostConnection();
    setHostConnection(connection);
    if (connection.connected) {
      try {
        setSequence(await bridge().sequenceGet());
      } catch {
        setSequence(null);
      }
    }
  }, []);

  useEffect(() => {
    void loadSettings();
    void refreshHosts();
    return () => {
      if (toastTimer.current !== null) {
        window.clearTimeout(toastTimer.current);
      }
    };
  }, [loadSettings, refreshHosts]);

  useEffect(() => {
    document.documentElement.dataset.reduceMotion = reduceMotion ? 'true' : 'false';
  }, [reduceMotion]);

  useEffect(() => {
    if (settings && !settings.firstRunComplete && screen === 'home') {
      setScreen('first-run');
    }
  }, [settings, screen]);

  const saveSettings = useCallback(async (next: Settings) => {
    await bridge().settingsSave(next);
    setSettings(next);
    setReduceMotionState(next.reduceMotion);
  }, []);

  const navigate = useCallback(
    (next: Screen) => {
      setHistory((previous) =>
        previous[previous.length - 1] === next
          ? previous
          : [...previous, screen],
      );
      setScreen(next);
    },
    [screen],
  );

  const back = useCallback(() => {
    setHistory((previous) => {
      if (previous.length === 0) return previous;
      const target = previous[previous.length - 1];
      setScreen(target);
      return previous.slice(0, -1);
    });
  }, []);

  const setReduceMotion = useCallback((value: boolean) => {
    setReduceMotionState(value);
  }, []);

  const value = useMemo<AppContextValue>(
    () => ({
      settings,
      settingsLoad,
      saveSettings,
      reloadSettings: loadSettings,
      screen,
      navigate,
      back,
      canGoBack: history.length > 0,
      hosts,
      hostConnection,
      refreshHosts,
      sequence,
      setSequence,
      silenceSelection,
      setSilenceSelection,
      captionDraft,
      setCaptionDraft,
      toast,
      notify,
      dismissToast,
      reduceMotion,
      setReduceMotion,
    }),
    [
      settings,
      settingsLoad,
      saveSettings,
      loadSettings,
      screen,
      navigate,
      back,
      history.length,
      hosts,
      hostConnection,
      refreshHosts,
      sequence,
      silenceSelection,
      setSilenceSelection,
      captionDraft,
      setCaptionDraft,
      toast,
      notify,
      dismissToast,
      reduceMotion,
      setReduceMotion,
    ],
  );

  return <AppContext.Provider value={value}>{children}</AppContext.Provider>;
}

export function useApp(): AppContextValue {
  const context = useContext(AppContext);
  if (!context) {
    throw new Error('useApp must be used inside AppProvider');
  }
  return context;
}
