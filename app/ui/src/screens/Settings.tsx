import { useEffect, useState } from 'react';
import { FolderOpen, RotateCcw, Wand2 } from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { readTextFile } from '../file';
import type { AppInfo, HostStatus, InstalledPack, Settings as SettingsValue } from '../types';
import {
  Banner,
  Button,
  Card,
  Modal,
  NumberField,
  Select,
  TextField,
  Toggle,
} from '../ui';

const STATUS_LABEL: Record<HostStatus, string> = {
  ready: 'Ready',
  needsSetup: 'Needs setup',
  untested: 'Untested',
  unsupported: 'Unsupported',
};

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
        <p className="page-subtitle">Loading settings…</p>
      </main>
    );
  }

  const patch = async (next: SettingsValue) => {
    setDraft(next);
    await saveSettings(next);
  };

  const reset = async () => {
    if (!window.confirm('Reset every setting to its default?')) return;
    const next = await bridge().settingsReset();
    setDraft(next);
    await reloadSettings();
    notify('Settings were reset to the defaults.', 'info');
  };

  return (
    <main className="content settings">
      <header className="page-head">
        <div>
          <h1 className="page-title">Settings</h1>
          <p className="page-subtitle">
            Preferences are stored per user on this machine. No account is
            needed.
          </p>
        </div>
      </header>

      <Card title="Compute" help="Auto uses the GPU when this build has one, then falls back to the CPU.">
        <div className="settings__grid">
          <Select
            label="Backend"
            value={draft.compute.backend}
            options={[
              { value: 'auto', label: 'Auto' },
              { value: 'gpu', label: 'GPU' },
              { value: 'cpu', label: 'CPU' },
            ]}
            onChange={(backend) =>
              void patch({
                ...draft,
                compute: { ...draft.compute, backend: backend as SettingsValue['compute']['backend'] },
              })
            }
          />
          <NumberField
            label="Threads"
            value={draft.compute.threads ?? 0}
            min={0}
            max={256}
            onValueChange={(threads) =>
              void patch({
                ...draft,
                compute: { ...draft.compute, threads: threads > 0 ? threads : undefined },
              })
            }
            help="0 lets the engine choose."
          />
        </div>
      </Card>

      <Card
        title="Models"
        help="Installed packs can be deleted or verified without losing settings."
        actions={
          <Button variant="secondary" onClick={() => navigate('packs')}>
            Manage packs
          </Button>
        }
      >
        <Toggle
          label="Download recommended packs during first run"
          checked={draft.models.autoDownload}
          onChange={(autoDownload) =>
            void patch({ ...draft, models: { ...draft.models, autoDownload } })
          }
        />
        <p className="settings__meta">
          Installed packs:{' '}
          {packs.filter((pack) => pack.state === 'installed').map((pack) => pack.id).join(', ') ||
            'none'}
        </p>
      </Card>

      <Card title="Appearance and motion">
        <Toggle
          label="Reduce motion"
          checked={draft.reduceMotion}
          onChange={(value) => void patch({ ...draft, reduceMotion: value })}
          help="Follows the operating system when this is off."
        />
        <p className="settings__meta">
          Current mode: {reduceMotion ? 'reduced motion' : 'full motion'}
        </p>
      </Card>

      <Card title="Presets" help="Presets are plain JSON files and can be shared with other editors.">
        <TextField
          label="Presets folder"
          value={draft.presetsFolder ?? ''}
          placeholder="Default app folder"
          onChange={(presetsFolder) =>
            void patch({ ...draft, presetsFolder: presetsFolder || undefined })
          }
        />
        <div className="settings__actions">
          <label className="btn btn--secondary">
            <FolderOpen size={16} strokeWidth={1.75} aria-hidden="true" />
            Import preset bundle
            <input
              type="file"
              className="sr-only"
              accept="application/json,.json"
              aria-label="Import preset bundle"
              onChange={async (event) => {
                const file = event.target.files?.[0];
                event.target.value = '';
                if (!file) return;
                try {
                  const parsed = JSON.parse(await readTextFile(file)) as {
                    silence?: unknown;
                    captions?: unknown;
                  };
                  if (!parsed.silence && !parsed.captions) {
                    throw new Error('the bundle has no silence or captions presets');
                  }
                  localStorage.setItem('svaraflow.presets', JSON.stringify(parsed));
                  notify('Preset bundle imported.', 'success');
                } catch (error) {
                  notify(`Preset import failed: ${String(error)}`, 'error');
                }
              }}
            />
          </label>
          <Button
            variant="secondary"
            onClick={() => {
              const stored = localStorage.getItem('svaraflow.presets') ?? '{}';
              const blob = new Blob([stored], { type: 'application/json' });
              const url = URL.createObjectURL(blob);
              const anchor = document.createElement('a');
              anchor.href = url;
              anchor.download = 'svaraflow-presets.json';
              anchor.click();
              URL.revokeObjectURL(url);
            }}
          >
            Export all presets
          </Button>
        </div>
      </Card>

      <Card title="Hosts" help="Status comes from the read-only host scan and assets/hosts.json.">
        {hosts.length === 0 ? (
          <Banner kind="warning">No tested host was found on this machine.</Banner>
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
          Run the first-run wizard again
        </Button>
      </Card>

      <Card title="About">
        <p className="settings__meta">
          SvaraFlow {info?.version ?? ''} · MIT licence · {info?.platform ?? ''}
        </p>
        <p className="settings__meta">
          Settings file: <code>{info?.settingsPath ?? ''}</code>
        </p>
        <div className="settings__actions">
          <Button variant="secondary" onClick={() => setLicencesOpen(true)}>
            Open-source licences
          </Button>
          <Button variant="secondary" onClick={() => void patch({ ...draft, updateCheck: !draft.updateCheck })}>
            Update check: {draft.updateCheck ? 'on' : 'off'}
          </Button>
          <Button variant="danger" onClick={() => void reset()}>
            <RotateCcw size={16} strokeWidth={1.75} aria-hidden="true" />
            Reset settings
          </Button>
        </div>
      </Card>

      <Modal
        open={licencesOpen}
        title="Open-source licences"
        onRequestClose={() => setLicencesOpen(false)}
        footer={
          <Button variant="primary" onClick={() => setLicencesOpen(false)}>
            Close
          </Button>
        }
      >
        <div className="licence-list">
          <p><strong>SvaraFlow</strong> — MIT, copyright Th3 A6add0n.</p>
          <p><strong>Lucide icons</strong> — ISC.</p>
          <p><strong>Tauri</strong> — MIT or Apache-2.0.</p>
          <p><strong>Symphonia, Rubato, whisper.cpp, ONNX Runtime</strong> — their own licences ship with the binary notices.</p>
          <p>Model packs are separate downloads with their own licence screens.</p>
        </div>
      </Modal>
    </main>
  );
}
