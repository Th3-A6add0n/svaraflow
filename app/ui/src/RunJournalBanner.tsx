import { useEffect, useState } from 'react';

import { useApp } from './app-context';
import { bridge } from './bridge';
import { describeError } from './errors';
import { COPY, restoreNotice } from './strings';
import { Banner, Button } from './ui';
import type { RunRecord } from './types';

/**
 * Offers restore after an app or host crash on the next app start.
 *
 * Rendered on the home screen (immediately after launch) and on the Silences
 * sections screen. The journal entry is cleared by the host after a
 * successful restore or by Dismiss.
 */
export function RunJournalBanner({ onRestored }: { onRestored?: () => void }) {
  const { notify, restoreBackup } = useApp();
  const [pending, setPending] = useState<RunRecord | null>(null);
  const [restoring, setRestoring] = useState(false);

  useEffect(() => {
    let alive = true;
    void bridge()
      .pendingRestore()
      .then((record) => {
        if (alive) setPending(record);
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, []);

  if (!pending) return null;

  const restore = async () => {
    setRestoring(true);
    try {
      const outcome = await restoreBackup(pending.backupId);
      setPending(null);
      notify(
        restoreNotice(
          `${COPY.silences.restoredSequence}${pending.sequenceName}.`,
          outcome,
        ),
        'success',
      );
      onRestored?.();
    } catch (error) {
      notify(`${COPY.silences.restoreFailed}${describeError(error)}`, 'error');
    } finally {
      setRestoring(false);
    }
  };

  const dismiss = async () => {
    try {
      await bridge().dismissPendingRestore();
      setPending(null);
    } catch (error) {
      notify(describeError(error), 'error');
    }
  };

  return (
    <Banner
      kind="warning"
      title={COPY.silences.restoreFromJournalTitle}
      action={
        <>
          <Button
            variant="secondary"
            loading={restoring}
            onClick={() => void restore()}
          >
            {COPY.silences.restoreNow}
          </Button>
          <Button variant="ghost" onClick={() => void dismiss()}>
            {COPY.silences.dismissJournal}
          </Button>
        </>
      }
    >
      {`${COPY.silences.restoreFromJournalBody} ${pending.sequenceName}`}
    </Banner>
  );
}
