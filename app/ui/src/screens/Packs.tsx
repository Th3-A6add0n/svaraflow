import { useEffect, useState } from 'react';
import { DownloadCloud, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { describeError } from '../errors';
import { formatBytes } from '../format';
import type { InstalledPack, PackManifest, ProgressInfo } from '../types';
import { Banner, Button, Card, Progress } from '../ui';

export function Packs() {
  const { notify } = useApp();
  const [packs, setPacks] = useState<PackManifest[]>([]);
  const [states, setStates] = useState<InstalledPack[]>([]);
  const [progress, setProgress] = useState<Record<string, ProgressInfo>>({});
  const [busy, setBusy] = useState<string | null>(null);

  const reload = async () => {
    setPacks(await bridge().listPacks());
    setStates(await bridge().installedPacks());
  };

  useEffect(() => {
    void reload();
  }, []);

  const stateFor = (id: string) => states.find((state) => state.id === id);

  const download = async (pack: PackManifest) => {
    setBusy(pack.id);
    try {
      const state = await bridge().downloadPack(pack.id, {
        onProgress: (event) => {
          setProgress((current) => ({ ...current, [pack.id]: event }));
        },
      });
      setStates((current) => [
        ...current.filter((entry) => entry.id !== pack.id),
        state,
      ]);
      notify(`${pack.name} is installed.`, 'success');
    } catch (error) {
      const code = (error as { code?: string }).code;
      notify(
        code === 'download_cancelled'
          ? `${pack.name} download cancelled.`
          : `Download failed: ${describeError(error)}`,
        code === 'download_cancelled' ? 'info' : 'error',
      );
    } finally {
      setBusy(null);
      setProgress((current) => {
        const next = { ...current };
        delete next[pack.id];
        return next;
      });
    }
  };

  const remove = async (pack: PackManifest) => {
    if (!window.confirm(`Delete the ${pack.name} pack? Downloading it again needs the network.`)) {
      return;
    }
    setBusy(pack.id);
    try {
      await bridge().deletePack(pack.id);
      await reload();
      notify(`${pack.name} was deleted.`, 'info');
    } catch (error) {
      notify(`Delete failed: ${describeError(error)}`, 'error');
    } finally {
      setBusy(null);
    }
  };

  const cancel = async (pack: PackManifest) => {
    await bridge().cancelPack(pack.id);
    notify(`Cancelling ${pack.name}.`, 'info');
  };

  const verify = async (pack: PackManifest) => {
    setBusy(pack.id);
    try {
      const ok = await bridge().verifyPack(pack.id);
      notify(
        ok ? `${pack.name} passed its checksum check.` : `${pack.name} is missing or damaged.`,
        ok ? 'success' : 'error',
      );
    } finally {
      setBusy(null);
    }
  };

  return (
    <main className="content">
      <header className="page-head">
        <div>
          <h1 className="page-title">Language packs</h1>
          <p className="page-subtitle">
            Models are downloaded separately, resume after a dropped
            connection and are checked with SHA-256 before they are used.
          </p>
        </div>
        <Button variant="ghost" onClick={() => void reload()}>
          <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" />
          Refresh
        </Button>
      </header>

      <div className="packs">
        {packs.map((pack) => {
          const state = stateFor(pack.id);
          const isInstalled = state?.state === 'installed';
          const size = pack.files.reduce((sum, file) => sum + file.size, 0);
          const downloadState = progress[pack.id];
          return (
            <Card key={pack.id} title={pack.name} help={`${pack.license.name} · ${formatBytes(size)}`}>
              <p className="packs__copy">{pack.attribution}</p>
              <details className="packs__licence">
                <summary>Licence · {pack.license.name}</summary>
                <p>{pack.license.text}</p>
                {pack.license.url ? (
                  <a href={pack.license.url} target="_blank" rel="noreferrer">
                    {pack.license.url}
                  </a>
                ) : null}
              </details>
              <div className="packs__meta">
                <span>{pack.languages.length ? pack.languages.join(', ') : 'Shared runtime'}</span>
                <span>
                  Needs {pack.minimumHardware.ramMb} MB RAM
                  {pack.minimumHardware.vramMb ? ` · ${pack.minimumHardware.vramMb} MB VRAM` : ''}
                </span>
              </div>
              {downloadState ? (
                <Progress
                  label={downloadState.message ?? `Downloading ${pack.name}`}
                  value={downloadState.percent}
                />
              ) : null}
              <p className="packs__meta">
                Downloads resume after a dropped connection and are checked with
                SHA-256 before use.
              </p>
              <div className="packs__actions">
                {busy === pack.id ? (
                  <Button variant="secondary" onClick={() => void cancel(pack)}>
                    Cancel
                  </Button>
                ) : null}
                {isInstalled ? (
                  <>
                    <span className="status-pill status-pill--success">Installed</span>
                    <Button
                      variant="secondary"
                      disabled={busy === pack.id}
                      onClick={() => void verify(pack)}
                    >
                      <ShieldCheck size={16} strokeWidth={1.75} aria-hidden="true" />
                      Verify
                    </Button>
                    <Button
                      variant="secondary"
                      disabled={busy === pack.id}
                      onClick={() => void download(pack)}
                    >
                      <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                      Re-download
                    </Button>
                    <Button
                      variant="danger"
                      disabled={busy === pack.id}
                      onClick={() => void remove(pack)}
                    >
                      <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
                      Delete
                    </Button>
                  </>
                ) : (
                  <Button
                    variant="primary"
                    loading={busy === pack.id}
                    onClick={() => void download(pack)}
                  >
                    <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                    Download
                  </Button>
                )}
              </div>
            </Card>
          );
        })}
        {packs.length === 0 ? (
          <Banner kind="info" title="No packs available">
            The pack catalog is empty. Reinstall the app or add a pack file.
          </Banner>
        ) : null}
      </div>
    </main>
  );
}


