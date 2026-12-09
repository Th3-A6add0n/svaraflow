import { useEffect, useMemo, useState } from 'react';
import {
  ArrowRight,
  CheckCircle2,
  DownloadCloud,
  MonitorUp,
  RefreshCw,
  Server,
  ShieldCheck,
} from 'lucide-react';

import { useApp } from '../app-context';
import { bridge } from '../bridge';
import { describeError } from '../errors';
import { formatBytes } from '../format';
import {
  HOST_STATUS_KIND as STATUS_KIND,
  HOST_STATUS_LABEL as STATUS_LABEL,
} from '../strings';
import type {
  DetectedHost,
  HostStatus,
  InstalledPack,
  PackManifest,
  ProgressInfo,
} from '../types';
import {
  Banner,
  Button,
  Card,
  Progress,
  SegmentedControl,
  Stepper,
  Toggle,
} from '../ui';

const STEPS = [
  { id: 'welcome', label: 'Welcome' },
  { id: 'hosts', label: 'Hosts' },
  { id: 'setup', label: 'Setup' },
  { id: 'models', label: 'Models' },
  { id: 'done', label: 'Done' },
];

function HostRow({ host }: { host: DetectedHost }) {
  return (
    <div className="host-row">
      <span className="host-row__icon" aria-hidden="true">
        <Server size={18} strokeWidth={1.75} />
      </span>
      <div className="host-row__copy">
        <strong>{host.name}</strong>
        <span className="host-row__version">{host.version}</span>
        <span className="host-row__note">{host.note}</span>
      </div>
      <span className={`status-pill status-pill--${STATUS_KIND[host.status]}`}>
        {STATUS_LABEL[host.status]}
      </span>
    </div>
  );
}

export function FirstRun() {
  const {
    settings,
    saveSettings,
    hosts,
    refreshHosts,
    navigate,
    notify,
    sequence,
  } = useApp();
  const [step, setStep] = useState(0);
  const [setupInfo, setSetupInfo] = useState({
    premiereReady: '',
    resolveScripting: '',
  });
  const [packs, setPacks] = useState<PackManifest[]>([]);
  const [installed, setInstalled] = useState<InstalledPack[]>([]);
  const [mode, setMode] = useState<'auto' | 'manual'>('auto');
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<Record<string, ProgressInfo>>({});
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [downloading, setDownloading] = useState<string | null>(null);

  useEffect(() => {
    void bridge().hostSetupInfo().then(setSetupInfo);
    void (async () => {
      const list = await bridge().listPacks();
      const states = await bridge().installedPacks();
      setPacks(list);
      setInstalled(states);
      const defaults = new Set(
        list
          .filter((pack) => pack.default || pack.kind === 'vad')
          .map((pack) => pack.id),
      );
      setSelected(defaults);
    })();
  }, []);

  const speechPacks = useMemo(
    () => packs.filter((pack) => pack.kind === 'speech' || pack.kind === 'vad'),
    [packs],
  );

  const installedIds = useMemo(
    () => new Set(installed.filter((pack) => pack.state === 'installed').map((pack) => pack.id)),
    [installed],
  );

  const totalBytes = useMemo(
    () =>
      speechPacks
        .filter((pack) => selected.has(pack.id))
        .reduce((sum, pack) => sum + pack.files.reduce((sub, file) => sub + file.size, 0), 0),
    [speechPacks, selected],
  );

  const premiere = hosts.find((host) => host.id === 'premiere');
  const resolve = hosts.find((host) => host.id === 'resolve');

  const installBridge = async () => {
    setInstalling(true);
    try {
      await bridge().installPremiereBridge();
      await refreshHosts();
      notify('Premiere bridge installed. Restart Premiere Pro.', 'success');
    } catch (error) {
      notify(`Install failed: ${describeError(error)}`, 'error');
    } finally {
      setInstalling(false);
    }
  };

  const checkResolve = async () => {
    setChecking(true);
    try {
      const ok = await bridge().checkResolveScripting();
      await refreshHosts();
      notify(
        ok
          ? 'Resolve scripting is enabled.'
          : 'Resolve scripting is still off. Follow the preference path.',
        ok ? 'success' : 'warning',
      );
    } catch (error) {
      notify(`Check failed: ${describeError(error)}`, 'error');
    } finally {
      setChecking(false);
    }
  };

  const downloadModels = async () => {
    const pending = speechPacks.filter(
      (pack) => selected.has(pack.id) && !installedIds.has(pack.id),
    );
    if (pending.length === 0) {
      setStep(4);
      return;
    }
    for (const pack of pending) {
      setDownloading(pack.id);
      try {
        const state = await bridge().downloadPack(pack.id, {
          onProgress: (event) => {
            setProgress((current) => ({ ...current, [pack.id]: event }));
          },
        });
        setInstalled((current) => [
          ...current.filter((entry) => entry.id !== pack.id),
          state,
        ]);
      } catch (error) {
        notify(`Download of ${pack.name} failed: ${describeError(error)}`, 'error');
        setDownloading(null);
        return;
      }
    }
    setDownloading(null);
    setStep(4);
  };

  const finish = async () => {
    if (settings) {
      await saveSettings({
        ...settings,
        firstRunComplete: true,
        models: {
          ...settings.models,
          selectedPacks: [...selected],
        },
      });
    }
    navigate('home');
  };

  const continueFrom = (next: number) => {
    setStep(next);
  };

  return (
    <div className="wizard">
      <header className="wizard__header">
        <h1 className="page-title">Set up SvaraFlow</h1>
        <Stepper steps={STEPS} current={step} onStepClick={(index) => setStep(index)} />
      </header>

      <div className="wizard__body">
        {step === 0 ? (
          <Card>
            <div className="wizard__welcome">
              <ShieldCheck size={44} strokeWidth={1.5} aria-hidden="true" />
              <h2>Everything stays on this machine</h2>
              <p>
                SvaraFlow is free and open source under the MIT licence. There
                are no accounts and no telemetry. Network use is limited to
                model downloads and an update check that asks first.
              </p>
              <p>
                This wizard finds your hosts, installs the Premiere bridge for
                this user and downloads only the language packs you choose.
              </p>
            </div>
          </Card>
        ) : null}

        {step === 1 ? (
          <Card
            title="Hosts found"
            help="SvaraFlow edits the active sequence through the host's own scripting interface."
            actions={
              <Button variant="ghost" onClick={() => void refreshHosts()}>
                <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" />
                Refresh
              </Button>
            }
          >
            {hosts.length === 0 ? (
              <Banner kind="warning" title="No tested host found">
                Install Premiere Pro 26.x or DaVinci Resolve Studio 21.x. You can
                finish setup now and connect later.
              </Banner>
            ) : (
              <div className="host-list">
                {hosts.map((host) => (
                  <HostRow key={host.id} host={host} />
                ))}
              </div>
            )}
            {sequence ? (
              <p className="wizard__meta">Open sequence: {sequence.name}</p>
            ) : (
              <p className="wizard__meta">No sequence is open yet.</p>
            )}
          </Card>
        ) : null}

        {step === 2 ? (
          <div className="wizard__stack">
            <Card title="Adobe Premiere Pro" help="The bridge is installed per user; no administrator rights.">
              {premiere ? (
                <div className="setup-block">
                  <div className="setup-block__status">
                    <StatusPill status={premiere.status} />
                    <span>{premiere.name} {premiere.version}</span>
                  </div>
                  {premiere.status === 'needsSetup' ? (
                    <>
                      <p>
                        Install the panel for this Windows user. Premiere Pro
                        must be restarted afterwards.
                      </p>
                      <Button
                        variant="primary"
                        loading={installing}
                        onClick={() => void installBridge()}
                      >
                        <MonitorUp size={16} strokeWidth={1.75} aria-hidden="true" />
                        Install Premiere bridge
                      </Button>
                    </>
                  ) : (
                    <Banner kind="success" title="Bridge ready">
                      {setupInfo.premiereReady || 'Restart Premiere Pro if it was open during setup.'}
                    </Banner>
                  )}
                </div>
              ) : (
                <Banner kind="info">
                  Premiere Pro was not found. You can install the bridge later
                  from Settings.
                </Banner>
              )}
            </Card>

            <Card
              title="DaVinci Resolve Studio"
              help="Resolve needs external scripting turned on once."
            >
              {resolve ? (
                <div className="setup-block">
                  <div className="setup-block__status">
                    <StatusPill status={resolve.status} />
                    <span>{resolve.name} {resolve.version}</span>
                  </div>
                  <p>
                    In Resolve, open{' '}
                    <code className="path-hint">
                      {setupInfo.resolveScripting ||
                        'Preferences > System > General > External scripting using > Local'}
                    </code>{' '}
                    and choose <strong>Local</strong>. Then check again.
                  </p>
                  <Button
                    variant="secondary"
                    loading={checking}
                    onClick={() => void checkResolve()}
                  >
                    <CheckCircle2 size={16} strokeWidth={1.75} aria-hidden="true" />
                    Re-check Resolve scripting
                  </Button>
                </div>
              ) : (
                <Banner kind="info">
                  DaVinci Resolve Studio was not found. Resolve Free is not
                  supported in v1.
                </Banner>
              )}
            </Card>
          </div>
        ) : null}

        {step === 3 ? (
          <Card
            title="Language models"
            help="Models are separate downloads with their own licences. Nothing ships in the app."
          >
            <SegmentedControl
              label="Download mode"
              value={mode}
              options={[
                { value: 'auto', label: 'Auto' },
                { value: 'manual', label: 'Manual' },
              ]}
              onChange={setMode}
            />
            <p className="wizard__meta">
              {mode === 'auto'
                ? `Downloads the recommended packs (${formatBytes(totalBytes)}).`
                : 'Tick the packs you need; each shows its size.'}
            </p>
            <div className="pack-picker">
              {speechPacks.map((pack) => {
                const size = pack.files.reduce((sum, file) => sum + file.size, 0);
                const isInstalled = installedIds.has(pack.id);
                const isSelected = mode === 'auto' ? pack.default || selected.has(pack.id) : selected.has(pack.id);
                const download = progress[pack.id];
                const languageCount = pack.languages.length;
                return (
                  <div className="pack-picker__row" key={pack.id}>
                    <Toggle
                      label={`${pack.name} · ${formatBytes(size)}`}
                      checked={isSelected || isInstalled}
                      disabled={isInstalled}
                      onChange={(checked) => {
                        setSelected((current) => {
                          const next = new Set(current);
                          if (checked) next.add(pack.id);
                          else next.delete(pack.id);
                          return next;
                        });
                      }}
                    />
                    <span className="pack-picker__meta">
                      {pack.license.name} ·{' '}
                      {languageCount === 0
                        ? 'shared runtime'
                        : `${languageCount} ${languageCount === 1 ? 'language' : 'languages'}`}
                    </span>
                    <details className="pack-picker__licence">
                      <summary>Licence text · {pack.license.name}</summary>
                      <p>{pack.license.text}</p>
                      {pack.license.url ? (
                        <a href={pack.license.url} target="_blank" rel="noreferrer">
                          {pack.license.url}
                        </a>
                      ) : null}
                    </details>
                    {download ? (
                      <Progress
                        label={download.message ?? `Downloading ${pack.name}`}
                        value={download.percent}
                      />
                    ) : isInstalled ? (
                      <span className="status-pill status-pill--success">Installed</span>
                    ) : null}
                  </div>
                );
              })}
            </div>
            {downloading ? (
              <Banner kind="info" title="Keep this window open">
                Downloads resume where they stopped after a dropped connection
                and are checked with SHA-256 before use.
              </Banner>
            ) : null}
          </Card>
        ) : null}

        {step === 4 ? (
          <Card>
            <div className="wizard__welcome">
              <CheckCircle2 size={44} strokeWidth={1.5} aria-hidden="true" />
              <h2>You are set</h2>
              <p>
                Open a sequence in your host and choose Silences or Captions
                from Home. Every run creates a backup first.
              </p>
            </div>
          </Card>
        ) : null}
      </div>

      <footer className="wizard__actions">
        <div className="wizard__actions-left">
          {step > 0 && step < 4 ? (
            <Button variant="ghost" onClick={() => setStep(step - 1)}>
              Back
            </Button>
          ) : null}
        </div>
        <div className="wizard__actions-right">
          {step === 0 ? (
            <Button variant="primary" onClick={() => continueFrom(1)}>
              Continue <ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 1 ? (
            <Button variant="primary" onClick={() => continueFrom(2)}>
              Continue <ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 2 ? (
            <Button variant="primary" onClick={() => continueFrom(3)}>
              Continue <ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 3 ? (
            <Button
              variant="primary"
              loading={downloading !== null}
              onClick={() => void downloadModels()}
            >
              <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
              {mode === 'auto' ? 'Download and continue' : 'Download selected'}
            </Button>
          ) : null}
          {step === 4 ? (
            <Button variant="primary" onClick={() => void finish()}>
              Open Home
            </Button>
          ) : null}
        </div>
      </footer>
    </div>
  );
}

function StatusPill({ status }: { status: HostStatus }) {
  return (
    <span className={`status-pill status-pill--${STATUS_KIND[status]}`}>
      {STATUS_LABEL[status]}
    </span>
  );
}


