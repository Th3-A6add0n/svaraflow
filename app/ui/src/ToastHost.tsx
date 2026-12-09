import { useApp } from './app-context';
import { Toast } from './ui';

/** The single pausable toast rendered by the app shell. */
export function ToastHost() {
  const { toast, dismissToast, setToastPaused } = useApp();
  if (!toast) return null;
  return (
    <Toast
      kind={toast.kind}
      message={toast.message}
      onClose={dismissToast}
      onPauseChange={setToastPaused}
    />
  );
}
