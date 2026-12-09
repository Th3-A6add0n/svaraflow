import { useEffect, useState } from 'react';
import { DownloadCloud, RefreshCw, ShieldCheck, Trash2 } from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { describeError } from '../errors';
import { formatBytes } from '../format';
import type { InstalledPack, PackManifest, ProgressInfo } from '../types';
import { Banner, Button, Card, Progress } from '../ui';
import { COPY } from '../strings';

export function Packs() {
  const { notify } = useApp();
  const [packs, setPacks] = useState<PackManifest[]>([]);
  const [states, setStates] = useState<InstalledPack[]>([]);
  const [progress, setProgress] = useState<Record<string, ProgressInfo>>({});
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [downloads, setDownloads] = useState<Set<string>>(new Set());
  const [errors, setErrors] = useState<Record<string, string>>({});

  const reload = async () => {
    setPacks(await bridge().listPacks());
    setStates(await bridge().installedPacks());
  };

  useEffect(() => {
    void reload();
  }, []);

  const stateFor = (id: string) => states.find((state) => state.id === id);

  const markBusy = (id: string) =>
    setBusy((current) => new Set(current).add(id));
  const clearBusy = (id: string) =>
    setBusy((current) => {
      const next = new Set(current);
      next.delete(id);
      return next;
    });
  const markDownloading = (id: string) =>
    setDownloads((current) => new Set(current).add(id));
  const clearDownloading = (id: string) =>
    setDownloads((current) => {
      const next = new Set(current);
      next.delete(id);
      return next;
    });

  const setPackError = (id: string, message: string | null) =>
    setErrors((current) => {
      const next = { ...current };
      if (message) next[id] = message;
      else delete next[id];
      return next;
    });

  const download = async (pack: PackManifest) => {
    markBusy(pack.id);
    markDownloading(pack.id);
    setPackError(pack.id, null);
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
      const message = describeError(error);
      if (code !== 'download_cancelled') setPackError(pack.id, message);
      notify(
        code === 'download_cancelled'
          ? `${pack.name} download cancelled.`
          : `Download failed: ${message}`,
        code === 'download_cancelled' ? 'info' : 'error',
      );
    } finally {
      clearDownloading(pack.id);
      clearBusy(pack.id);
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
    markBusy(pack.id);
    setPackError(pack.id, null);
    try {
      await bridge().deletePack(pack.id);
      await reload();
      notify(`${pack.name} was deleted.`, 'info');
    } catch (error) {
      const message = describeError(error);
      setPackError(pack.id, message);
      notify(`Delete failed: ${message}`, 'error');
    } finally {
      clearBusy(pack.id);
    }
  };

  const cancel = async (pack: PackManifest) => {
    await bridge().cancelPack(pack.id);
    notify(`Cancelling ${pack.name}.`, 'info');
  };

  const verify = async (pack: PackManifest) => {
    markBusy(pack.id);
    setPackError(pack.id, null);
    try {
      await bridge().verifyPack(pack.id);
      notify(`${pack.name} passed its checksum check.`, 'success');
    } catch (error) {
      const code = (error as { code?: string }).code;
      const message = describeError(error);
      setPackError(pack.id, message);
      if (
        code === 'pack_missing' ||
        code === 'pack_size' ||
        code === 'pack_checksum' ||
        code === 'pack_verify'
      ) {
        notify(`${pack.name} is missing or damaged. ${message}`, 'error');
      } else {
        notify(`Verify failed: ${message}`, 'error');
      }
    } finally {
      clearBusy(pack.id);
    }
  };

  return (
    <main className="content">
      <header className="page-head">
        <div>
          <h1 className="page-title">{COPY.packs.languagePacks}</h1>
          <p className="page-subtitle">
            {COPY.packs.modelsAreDownloadedSeparatelyResumeAfter}</p>
        </div>
        <Button variant="ghost" onClick={() => void reload()}>
          <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" />
          {COPY.packs.refresh}</Button>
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
                <summary>{COPY.packs.licence}{pack.license.name}</summary>
                <p>{pack.license.text}</p>
                {pack.license.url ? (
                  <a href={pack.license.url} target="_blank" rel="noreferrer">
                    {pack.license.url}
                  </a>
                ) : null}
              </details>
              <div className="packs__meta">
                <span>{pack.languages.length ? pack.languages.join(', ') : COPY.packs.sharedRuntime}</span>
                <span>
                  {COPY.packs.needs}{pack.minimumHardware.ramMb} {COPY.packs.mBRAM}{pack.minimumHardware.vramMb ? ` · ${pack.minimumHardware.vramMb} MB VRAM` : ''}
                </span>
              </div>
              {downloadState ? (
                <Progress
                  label={downloadState.message ?? `Downloading ${pack.name}`}
                  value={downloadState.percent}
                />
              ) : null}
              <p className="packs__meta">
                {COPY.packs.downloadsResumeAfterADroppedConnection}</p>
              {errors[pack.id] ? (
                <Banner kind="error" title={COPY.packs.errorTitle}>
                  {errors[pack.id]}
                </Banner>
              ) : null}
              <div className="packs__actions">
                {downloads.has(pack.id) ? (
                  <Button variant="secondary" onClick={() => void cancel(pack)}>
                    {COPY.packs.cancel}</Button>
                ) : null}
                {isInstalled ? (
                  <>
                    <span className="status-pill status-pill--success">{COPY.packs.installed}</span>
                    <Button
                      variant="secondary"
                      disabled={busy.has(pack.id)}
                      onClick={() => void verify(pack)}
                    >
                      <ShieldCheck size={16} strokeWidth={1.75} aria-hidden="true" />
                      {COPY.packs.verify}</Button>
                    <Button
                      variant="secondary"
                      disabled={busy.has(pack.id)}
                      onClick={() => void download(pack)}
                    >
                      <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                      {COPY.packs.reDownload}</Button>
                    <Button
                      variant="danger"
                      disabled={busy.has(pack.id)}
                      onClick={() => void remove(pack)}
                    >
                      <Trash2 size={16} strokeWidth={1.75} aria-hidden="true" />
                      {COPY.packs.delete}</Button>
                  </>
                ) : downloads.has(pack.id) ? null : (
                  <Button
                    variant="primary"
                    loading={busy.has(pack.id)}
                    onClick={() => void download(pack)}
                  >
                    <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                    {COPY.packs.download}</Button>
                )}
              </div>
            </Card>
          );
        })}
        {packs.length === 0 ? (
          <Banner kind="info" title={COPY.packs.noPacksAvailable}>
            {COPY.packs.thePackCatalogIsEmptyReinstall}</Banner>
        ) : null}
      </div>
    </main>
  );
}


