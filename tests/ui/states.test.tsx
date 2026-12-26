import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import App from '../../app/ui/src/App';
import { setBridge } from '../../app/ui/src/bridge';
import { MockBridge } from './mock-bridge';
import { stateCopy } from '../../app/ui/src/strings';
import type {
  HostConnection,
  RestoreOutcome,
  RunRecord,
  ScopeSelection,
  SequenceInfo,
} from '../../app/ui/src/types';

const completedSettings = {
  schemaVersion: 1,
  reduceMotion: false,
  compute: { backend: 'auto' },
  models: { autoDownload: true, selectedPacks: [] },
  updateCheck: true,
  firstRunComplete: true,
  updatePromptDismissed: false,
  acknowledgedUntestedHosts: [],
};

function useSettings() {
  localStorage.setItem('svaraflow.settings', JSON.stringify(completedSettings));
}

async function openSilences() {
  useSettings();
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole('heading', { name: 'What are we fixing today?' });
  await user.click(screen.getByText('Open Silences'));
  await screen.findByRole('heading', { name: 'Silences · Sections' });
  return user;
}

async function openCaptionsLanguage() {
  useSettings();
  localStorage.setItem('svaraflow.packs', JSON.stringify(['hinglish', 'global', 'silero-v6']));
  const user = userEvent.setup();
  render(<App />);
  await screen.findByRole('heading', { name: 'What are we fixing today?' });
  await user.click(screen.getByText('Open Captions'));
  await screen.findByRole('heading', { name: 'Captions · Sections' });
  await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
  );
  await user.click(screen.getByRole('button', { name: 'Validate sections' }));
  await screen.findByRole('heading', { name: 'Captions · Language' });
  return user;
}

async function openSilencesRun() {
  const user = await openSilences();
  await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
  );
  await user.click(screen.getByRole('button', { name: 'Validate sections' }));
  await screen.findByRole('heading', { name: 'Silences · Settings' });
  await screen.findByText(/will be removed/);
  await user.click(screen.getByRole('button', { name: 'Cut silences' }));
  return user;
}

describe('D15 states', () => {
  beforeEach(() => {
    localStorage.clear();
    setBridge(new MockBridge({ instant: true }));
  });

  afterEach(() => {
    setBridge(null);
  });

  it('renders noHost from the real connection state, not the host count', async () => {
    class DisconnectedBridge extends MockBridge {
      override async hostConnection(): Promise<HostConnection> {
        return { connected: false, host: null };
      }
    }
    setBridge(new DisconnectedBridge({ instant: true }));
    useSettings();
    render(<App />);
    expect(await screen.findByText(stateCopy('noHost'))).toBeInTheDocument();
    expect(screen.getByText('Run setup')).toBeInTheDocument();
  });

  it('clears the sequence and renders noSequence', async () => {
    class NoSequenceBridge extends MockBridge {
      override async sequenceGet(): Promise<SequenceInfo> {
        throw Object.assign(new Error('no sequence'), { code: 'sequence_missing' });
      }
    }
    setBridge(new NoSequenceBridge({ instant: true }));
    const user = await openSilences();
    expect(screen.getByText('No sequence open')).toBeInTheDocument();
    expect(screen.getByText(stateCopy('noSequence'))).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();
  });

  it('distinguishes an empty scope from a sequence with no tracks', async () => {
    class EmptyScopeBridge extends MockBridge {
      override async scopeGet(mode: ScopeSelection['mode']): Promise<ScopeSelection> {
        return { mode, ranges: [], trackIds: [], selectedClipIds: [] };
      }
    }
    setBridge(new EmptyScopeBridge({ instant: true }));
    let user = await openSilences();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    expect(await screen.findByText(stateCopy('emptyScope'))).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Validate sections' })).toBeDisabled();

    class NoTracksBridge extends MockBridge {
      override async sequenceGet(): Promise<SequenceInfo> {
        return { ...(await super.sequenceGet()), tracks: [] };
      }
    }
    cleanup();
    setBridge(new NoTracksBridge({ instant: true }));
    user = await openSilences();
    expect(screen.getByText(stateCopy('noTracks'))).toBeInTheDocument();
    expect(screen.getAllByText(/no audio tracks/i).length).toBeGreaterThan(0);
  });

  it('renders the locked-track warning while keeping the run allowed', async () => {
    const user = await openSilences();
    expect(screen.getByText(stateCopy('lockedTracks'))).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: 'Entire timeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Validate sections' })).toBeEnabled(),
    );
  });

  it('renders modelMissing for a checksum-damaged pack and offers the packs screen', async () => {
    class DamagedPackBridge extends MockBridge {
      override async transcribe(): Promise<never> {
        throw Object.assign(new Error('checksum'), { code: 'pack_checksum' });
      }
    }
    setBridge(new DamagedPackBridge({ instant: true }));
    const user = await openCaptionsLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    expect(
      await screen.findByRole('heading', { name: 'Captions · Transcribing' }),
    ).toBeInTheDocument();
    expect(await screen.findByText(stateCopy('modelMissing'))).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open packs' })).toBeInTheDocument();
  });

  it('renders gpuFallback and guardFired on the captions settings screen', async () => {
    class FallbackBridge extends MockBridge {
      override async transcribe(
        request: Parameters<MockBridge['transcribe']>[0],
        handlers: Parameters<MockBridge['transcribe']>[1],
      ) {
        const outcome = await super.transcribe(request, handlers);
        return {
          ...outcome,
          backend: 'cpu' as const,
          gpuFallback: 'Vulkan device lost.',
          transcript: {
            ...outcome.transcript,
            guardEvents: [
              { windowStartMs: 0, action: 'initial' },
              { windowStartMs: 0, action: 'retry_no_context' },
            ],
          },
        };
      }
    }
    setBridge(new FallbackBridge({ instant: true }));
    const user = await openCaptionsLanguage();
    await user.click(screen.getByRole('button', { name: /Transcribe/ }));
    await screen.findByRole('heading', { name: 'Captions · Settings' }, { timeout: 5000 });
    expect(await screen.findByText(stateCopy('gpuFallback'), { exact: false })).toBeInTheDocument();
    expect(await screen.findByText(stateCopy('guardFired'))).toBeInTheDocument();
  });

  it('renders backupFailed when the backup cannot be created', async () => {
    class BackupFailBridge extends MockBridge {
      override async silenceRun(): Promise<never> {
        throw Object.assign(new Error('backup failed'), { code: 'backup_failed' });
      }
    }
    setBridge(new BackupFailBridge({ instant: true }));
    await openSilencesRun();
    expect(await screen.findByText(stateCopy('backupFailed'))).toBeInTheDocument();
  });

  it('renders diskLow when the cut runs out of space', async () => {
    class DiskFullBridge extends MockBridge {
      override async silenceRun(): Promise<never> {
        throw Object.assign(new Error('disk full'), { code: 'disk_full' });
      }
    }
    setBridge(new DiskFullBridge({ instant: true }));
    await openSilencesRun();
    expect(await screen.findByText(stateCopy('diskLow'), {}, { timeout: 4000 })).toBeInTheDocument();
  }, 15_000);

  it('renders bridgeLost with a Restore backup action', async () => {
    class LostBridge extends MockBridge {
      restoreCalls = 0;
      override async silenceRun(
        jobId: string,
        _request: Parameters<MockBridge['silenceRun']>[1],
        handlers: Parameters<MockBridge['silenceRun']>[2],
      ): Promise<never> {
        handlers.onProgress({ jobId, stage: 'backed_up', percent: 49, backupId: 'backup-lost' });
        handlers.onProgress({ jobId, stage: 'cutting', percent: 55, backupId: 'backup-lost' });
        throw Object.assign(new Error('bridge lost'), { code: 'host_disconnected' });
      }
      override async restore(backupId: string): Promise<RestoreOutcome> {
        this.restoreCalls += 1;
        if (this.restoreCalls === 1) {
          throw Object.assign(new Error('bridge still down'), { code: 'host_disconnected' });
        }
        return super.restore(backupId);
      }
    }
    setBridge(new LostBridge({ instant: true }));
    await openSilencesRun();
    expect(
      await screen.findByText(stateCopy('bridgeLost'), {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Restore backup' })).toBeInTheDocument();
  }, 15_000);

  it('renders a Restore action on the sections screen after a lost bridge', async () => {
    const run: RunRecord = {
      id: 'run-1',
      kind: 'silence',
      sequenceName: 'Podcast episode 12',
      backupId: 'backup-1',
      at: '2026-12-09T00:00:00Z',
      restoreAvailable: true,
    };
    class HistoryBridge extends MockBridge {
      override async hostConnection(): Promise<HostConnection> {
        return { connected: false, host: null };
      }

      override async runHistory(): Promise<RunRecord[]> {
        return [run];
      }
    }
    setBridge(new HistoryBridge({ instant: true }));
    await openSilences();
    expect(await screen.findByRole('button', { name: 'Restore backup' })).toBeInTheDocument();
  });
});
