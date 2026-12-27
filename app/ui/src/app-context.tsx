import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react';

import { bridge } from './bridge';
import type {
  ClipSpec,
  DetectedHost,
  HostConnection,
  Range,
  RestoreOutcome,
  Screen,
  SequenceInfo,
  Settings,
  SettingsLoad,
  SilenceSelection,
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
  clips?: ClipSpec[];
  range?: Range;
  backend?: 'cpu' | 'gpu';
  gpuFallback?: string;
  detectedLanguage?: string;
  languageQuestion?: boolean;
  uncertainWindows?: number;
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
  restoreBackup: (backupId: string) => Promise<RestoreOutcome>;
  silenceSelection: SilenceSelection | null;
  setSilenceSelection: (selection: SilenceSelection | null) => void;
  captionDraft: CaptionDraft | null;
  setCaptionDraft: (draft: CaptionDraft | null) => void;
  toast: Toast | null;
  notify: (message: string, kind?: ToastKind) => void;
  dismissToast: () => void;
  toastPaused: boolean;
  setToastPaused: (paused: boolean) => void;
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
  const [silenceSelection, setSilenceSelection] = useState<SilenceSelection | null>(null);
  const [captionDraft, setCaptionDraft] = useState<CaptionDraft | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [toastPaused, setToastPaused] = useState(false);
  const [reduceMotion, setReduceMotionState] = useState(false);

  const dismissToast = useCallback(() => {
    setToastPaused(false);
    setToast(null);
  }, []);

  const notify = useCallback(
    (message: string, kind: ToastKind = 'info') => {
      setToastPaused(false);
      setToast({ id: Date.now(), message, kind });
    },
    [],
  );

  useEffect(() => {
    if (!toast || toastPaused) return;
    const timer = window.setTimeout(() => {
      setToast(null);
    }, 4000);
    return () => window.clearTimeout(timer);
  }, [toast, toastPaused]);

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
    } else {
      setSequence(null);
      setSilenceSelection(null);
      setCaptionDraft(null);
    }
  }, []);

  useEffect(() => {
    void loadSettings();
    void refreshHosts();
    let unlisten: (() => void) | null = null;
    void bridge()
      .onHostEvent(() => void refreshHosts())
      .then((stop) => {
        unlisten = stop;
      })
      .catch(() => undefined);
    return () => unlisten?.();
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

  const restoreBackup = useCallback(async (backupId: string): Promise<RestoreOutcome> => {
    const outcome = await bridge().restore(backupId);
    const previousId = outcome.previousSequenceId;
    const nextId = outcome.sequenceId;
    if (previousId && nextId && previousId !== nextId) {
      setSequence((current) =>
        current && current.id === previousId
          ? { ...current, id: nextId, name: outcome.sequenceName ?? current.name }
          : current,
      );
      setCaptionDraft((draft) =>
        draft && draft.sequenceId === previousId
          ? {
              ...draft,
              sequenceId: nextId,
              sequenceName: outcome.sequenceName ?? draft.sequenceName,
            }
          : draft,
      );
      // Pull the authoritative sequence metadata (track flags, frame size)
      // from the host; ignore stale answers if the user switched sequences.
      void bridge()
        .sequenceGet()
        .then((fresh) => {
          if (fresh.id === nextId) setSequence(fresh);
        })
        .catch(() => undefined);
    }
    return outcome;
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
      restoreBackup,
      silenceSelection,
      setSilenceSelection,
      captionDraft,
      setCaptionDraft,
      toast,
      notify,
      dismissToast,
      toastPaused,
      setToastPaused,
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
      restoreBackup,
      silenceSelection,
      setSilenceSelection,
      captionDraft,
      setCaptionDraft,
      toast,
      notify,
      dismissToast,
      toastPaused,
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
