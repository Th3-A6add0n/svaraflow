import { useEffect, useState } from 'react';
import { FolderOpen, RotateCcw, Wand2 } from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { readTextFile } from '../file';
import { COPY, HOST_STATUS_LABEL as STATUS_LABEL } from '../strings';
import type { AppInfo, InstalledPack, PresetBundle, Settings as SettingsValue } from '../types';
import {
  Banner,
  Button,
  Card,
  Modal,
  NumberField,
  Select,
  Toggle,
} from '../ui';

export function Settings() {
  const { settings, saveSettings, reloadSettings, navigate, notify, hosts, reduceMotion } =
    useApp();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [draft, setDraft] = useState<SettingsValue | null>(settings);
  const [packs, setPacks] = useState<InstalledPack[]>([]);
  const [licencesOpen, setLicencesOpen] = useState(false);

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  useEffect(() => {
    void bridge().appInfo().then(setInfo);
    void bridge().installedPacks().then(setPacks);
  }, []);

  if (!draft) {
    return (
      <main className="content">
        <p className="page-subtitle">{COPY.settings.loadingSettings}</p>
      </main>
    );
  }

  const patch = async (next: SettingsValue) => {
    setDraft(next);
    await saveSettings(next);
  };

  const reset = async () => {
    if (!window.confirm(COPY.settings.resetEverySettingToItsDefault)) return;
    const next = await bridge().settingsReset();
    setDraft(next);
    await reloadSettings();
    notify(COPY.settings.settingsWereResetToTheDefaults, 'info');
  };

  const saveMerged = async (
    kind: 'silence' | 'captions',
    imported: PresetBundle<unknown>,
  ) => {
    const existing = await bridge().presetUserLoad<unknown>(kind);
    const byId = new Map(existing.presets.map((preset) => [preset.id, preset]));
    for (const preset of imported.presets) {
      byId.set(preset.id, { ...preset, builtin: false });
    }
    await bridge().presetUserSave(kind, {
      ...existing,
      presets: [...byId.values()],
    });
  };

  return (
    <main className="content settings">
      <header className="page-head">
        <div>
          <h1 className="page-title">{COPY.settings.settings}</h1>
          <p className="page-subtitle">
            {COPY.settings.preferencesAreStoredPerUserOn}</p>
        </div>
      </header>

      <Card title={COPY.settings.compute} help={COPY.settings.autoUsesTheGPUWhenThis}>
        <div className="settings__grid">
          <Select
            label={COPY.settings.backend}
            value={draft.compute.backend}
            options={[
              { value: 'auto', label: COPY.settings.auto },
              { value: 'gpu', label: COPY.settings.gPU },
              { value: 'cpu', label: COPY.settings.cPU },
            ]}
            onChange={(backend) =>
              void patch({
                ...draft,
                compute: { ...draft.compute, backend: backend as SettingsValue['compute']['backend'] },
              })
            }
          />
          <NumberField
            label={COPY.settings.threads}
            value={draft.compute.threads ?? 0}
            min={0}
            max={64}
            onValueChange={(threads) =>
              void patch({
                ...draft,
                compute: { ...draft.compute, threads: threads > 0 ? threads : undefined },
              })
            }
            help={COPY.settings.copy8}
          />
        </div>
      </Card>

      <Card
        title={COPY.settings.models}
        help={COPY.settings.installedPacksCanBeDeletedOr}
        actions={
          <Button variant="secondary" onClick={() => navigate('packs')}>
            {COPY.settings.managePacks}</Button>
        }
      >
        <Toggle
          label={COPY.settings.downloadRecommendedPacksDuringFirstRun}
          checked={draft.models.autoDownload}
          onChange={(autoDownload) =>
            void patch({ ...draft, models: { ...draft.models, autoDownload } })
          }
        />
        <p className="settings__meta">
          {COPY.settings.installedPacks}{' '}
          {packs.filter((pack) => pack.state === 'installed').map((pack) => pack.id).join(', ') ||
            'none'}
        </p>
      </Card>

      <Card title={COPY.settings.appearanceAndMotion}>
        <Toggle
          label={COPY.settings.reduceMotion}
          checked={draft.reduceMotion}
          onChange={(value) => void patch({ ...draft, reduceMotion: value })}
          help={COPY.settings.followsTheOperatingSystemWhenThis}
        />
        <p className="settings__meta">
          {COPY.settings.currentMode}{reduceMotion ? COPY.settings.reducedMotion : COPY.settings.fullMotion}
        </p>
      </Card>

      <Card title={COPY.settings.presets} help={COPY.settings.presetsArePlainJSONFilesAnd}>
        <p className="settings__meta">
          {COPY.settings.userPresetsAreStoredIn}<code>{info?.presetsFolder ?? COPY.settings.theApplicationDataFolder}</code>.
        </p>
        <div className="settings__actions">
          <label className="btn btn--secondary">
            <FolderOpen size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.settings.importPresetBundle}<input
              type="file"
              className="sr-only"
              accept="application/json,.json"
              aria-label={COPY.settings.importPresetBundle}
              onChange={async (event) => {
                const file = event.target.files?.[0];
                event.target.value = '';
                if (!file) return;
                try {
                  const text = await readTextFile(file);
                  const parsed = JSON.parse(text) as {
                    silence?: unknown;
                    captions?: unknown;
                  };
                  if (!parsed.silence && !parsed.captions) {
                    throw new Error('the bundle has no silence or captions presets');
                  }
                  if (parsed.silence) {
                    const imported = await bridge().presetImport<unknown>(
                      'silence',
                      JSON.stringify(parsed.silence),
                    );
                    await saveMerged('silence', imported);
                  }
                  if (parsed.captions) {
                    const imported = await bridge().presetImport<unknown>(
                      'captions',
                      JSON.stringify(parsed.captions),
                    );
                    await saveMerged('captions', imported);
                  }
                  notify(COPY.settings.presetBundleImported, 'success');
                } catch (error) {
                  notify(`Preset import failed: ${String(error)}`, 'error');
                }
              }}
            />
          </label>
          <Button
            variant="secondary"
            onClick={() => {
              void (async () => {
                try {
                  const silence = await bridge().presetUserLoad('silence');
                  const captions = await bridge().presetUserLoad('captions');
                  const parts: string[] = [];
                  if (silence.presets.length > 0) {
                    parts.push(`"silence":${await bridge().presetExport('silence', silence)}`);
                  }
                  if (captions.presets.length > 0) {
                    parts.push(`"captions":${await bridge().presetExport('captions', captions)}`);
                  }
                  if (parts.length === 0) {
                    notify(COPY.settings.thereAreNoUserPresetsTo, 'info');
                    return;
                  }
                  const blob = new Blob([`{${parts.join(',')}}`], {
                    type: 'application/json',
                  });
                  const url = URL.createObjectURL(blob);
                  const anchor = document.createElement('a');
                  anchor.href = url;
                  anchor.download = 'svaraflow-presets.json';
                  anchor.click();
                  URL.revokeObjectURL(url);
                } catch (error) {
                  notify(`Preset export failed: ${String(error)}`, 'error');
                }
              })();
            }}
          >
            {COPY.settings.exportAllPresets}</Button>
        </div>
      </Card>

      <Card title={COPY.settings.hosts} help={COPY.settings.statusComesFromTheReadOnly}>
        {hosts.length === 0 ? (
          <Banner kind="warning">{COPY.settings.noTestedHostWasFoundOn}</Banner>
        ) : (
          <ul className="settings__hosts">
            {hosts.map((host) => (
              <li key={host.id}>
                <strong>{host.name}</strong> {host.version}
                <span className="settings__host-status">{STATUS_LABEL[host.status]}</span>
              </li>
            ))}
          </ul>
        )}
        <Button variant="secondary" onClick={() => navigate('first-run')}>
          <Wand2 size={16} strokeWidth={1.75} aria-hidden="true" />
          {COPY.settings.runTheFirstRunWizardAgain}</Button>
      </Card>

      <Card title={COPY.settings.about}>
        <p className="settings__meta">
          {COPY.settings.svaraFlow}{info?.version ?? ''} {COPY.settings.mITLicence}{info?.platform ?? ''}
        </p>
        <p className="settings__meta">
          {COPY.settings.settingsFile}<code>{info?.settingsPath ?? ''}</code>
        </p>
        <div className="settings__actions">
          <Button variant="secondary" onClick={() => setLicencesOpen(true)}>
            {COPY.settings.openSourceLicences}</Button>
          <Button variant="secondary" onClick={() => void patch({ ...draft, updateCheck: !draft.updateCheck })}>
            {COPY.settings.updateCheck}{draft.updateCheck ? 'on' : 'off'}
          </Button>
          <Button variant="danger" onClick={() => void reset()}>
            <RotateCcw size={16} strokeWidth={1.75} aria-hidden="true" />
            {COPY.settings.resetSettings}</Button>
        </div>
      </Card>

      <Modal
        open={licencesOpen}
        title={COPY.settings.openSourceLicences}
        onRequestClose={() => setLicencesOpen(false)}
        footer={
          <Button variant="primary" onClick={() => setLicencesOpen(false)}>
            {COPY.settings.close}</Button>
        }
      >
        <div className="licence-list">
          <p><strong>{COPY.settings.svaraFlow2}</strong> {COPY.settings.mITCopyrightTh3A6add0n}</p>
          <p><strong>{COPY.settings.lucideIcons}</strong> {COPY.settings.iSC}</p>
          <p><strong>{COPY.settings.tauri}</strong> {COPY.settings.mITOrApache20}</p>
          <p><strong>{COPY.settings.symphoniaRubatoWhisperCppONNXRuntime}</strong> {COPY.settings.theirOwnLicencesShipWithThe}</p>
          <p>{COPY.settings.modelPacksAreSeparateDownloadsWith}</p>
        </div>
      </Modal>
    </main>
  );
}
