import { useEffect, useMemo, useRef, useState } from 'react';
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
import { COPY, HOST_STATUS_KIND as STATUS_KIND, HOST_STATUS_LABEL as STATUS_LABEL } from '../strings';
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
  { id: 'welcome', label: COPY.firstRun.welcome },
  { id: 'hosts', label: COPY.firstRun.hosts },
  { id: 'setup', label: COPY.firstRun.setup },
  { id: 'models', label: COPY.firstRun.models },
  { id: 'done', label: COPY.firstRun.done },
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
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [downloading, setDownloading] = useState<string | null>(null);
  const initialised = useRef(false);

  useEffect(() => {
    void bridge().hostSetupInfo().then(setSetupInfo);
  }, []);

  useEffect(() => {
    if (!settings || initialised.current) return;
    initialised.current = true;
    setMode(settings.models.autoDownload === false ? 'manual' : 'auto');
    void (async () => {
      const list = await bridge().listPacks();
      const states = await bridge().installedPacks();
      setPacks(list);
      setInstalled(states);
      const recommended = new Set(
        list
          .filter(
            (pack) =>
              pack.default || pack.kind === 'vad' || pack.id === 'global',
          )
          .map((pack) => pack.id),
      );
      const saved = settings.models.selectedPacks.filter((id) =>
        list.some((pack) => pack.id === id),
      );
      setSelected(saved.length > 0 ? new Set(saved) : recommended);
    })();
  }, [settings]);

  const speechPacks = useMemo(
    () => packs.filter((pack) => pack.kind === 'speech' || pack.kind === 'vad'),
    [packs],
  );

  const installedIds = useMemo(
    () => new Set(installed.filter((pack) => pack.state === 'installed').map((pack) => pack.id)),
    [installed],
  );

  const autoIds = useMemo(
    () =>
      new Set(
        speechPacks
          .filter(
            (pack) =>
              pack.default || pack.kind === 'vad' || pack.id === 'global',
          )
          .map((pack) => pack.id),
      ),
    [speechPacks],
  );

  const chosenIds = mode === 'auto' ? autoIds : selected;
  const hasErrors = Object.keys(errors).length > 0;

  const totalBytes = useMemo(
    () =>
      speechPacks
        .filter((pack) => chosenIds.has(pack.id))
        .reduce((sum, pack) => sum + pack.files.reduce((sub, file) => sub + file.size, 0), 0),
    [speechPacks, chosenIds],
  );

  const premiere = hosts.find((host) => host.id === 'premiere');
  const resolve = hosts.find((host) => host.id === 'resolve');

  const installBridge = async () => {
    setInstalling(true);
    try {
      await bridge().installPremiereBridge();
      await refreshHosts();
      notify(COPY.firstRun.premiereBridgeInstalledRestartPremierePro, 'success');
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
      (pack) => chosenIds.has(pack.id) && !installedIds.has(pack.id),
    );
    setErrors({});
    if (pending.length === 0) {
      setStep(4);
      return;
    }
    let failures = 0;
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
        failures += 1;
        const message = describeError(error);
        setErrors((current) => ({ ...current, [pack.id]: message }));
        notify(`Download of ${pack.name} failed: ${message}`, 'error');
      } finally {
        setProgress((current) => {
          const next = { ...current };
          delete next[pack.id];
          return next;
        });
      }
    }
    setDownloading(null);
    if (failures === 0) setStep(4);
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
        <h1 className="page-title">{COPY.firstRun.setUpSvaraFlow}</h1>
        <Stepper steps={STEPS} current={step} onStepClick={(index) => setStep(index)} />
      </header>

      <div className="wizard__body">
        {step === 0 ? (
          <Card>
            <div className="wizard__welcome">
              <ShieldCheck size={44} strokeWidth={1.5} aria-hidden="true" />
              <h2>{COPY.firstRun.everythingStaysOnThisMachine}</h2>
              <p>
                {COPY.firstRun.svaraFlowIsFreeAndOpenSource}</p>
              <p>
                {COPY.firstRun.thisWizardFindsYourHostsInstalls}</p>
            </div>
          </Card>
        ) : null}

        {step === 1 ? (
          <Card
            title={COPY.firstRun.hostsFound}
            help={COPY.firstRun.svaraFlowEditsTheActiveSequenceThrough}
            actions={
              <Button variant="ghost" onClick={() => void refreshHosts()}>
                <RefreshCw size={16} strokeWidth={1.75} aria-hidden="true" />
                {COPY.firstRun.refresh}</Button>
            }
          >
            {hosts.length === 0 ? (
              <Banner kind="warning" title={COPY.firstRun.noTestedHostFound}>
                {COPY.firstRun.installPremierePro26XOr}</Banner>
            ) : (
              <div className="host-list">
                {hosts.map((host) => (
                  <HostRow key={host.id} host={host} />
                ))}
              </div>
            )}
            {sequence ? (
              <p className="wizard__meta">{COPY.firstRun.openSequence}{sequence.name}</p>
            ) : (
              <p className="wizard__meta">{COPY.firstRun.noSequenceIsOpenYet}</p>
            )}
          </Card>
        ) : null}

        {step === 2 ? (
          <div className="wizard__stack">
            <Card title={COPY.firstRun.adobePremierePro} help={COPY.firstRun.theBridgeIsInstalledPerUser}>
              {premiere ? (
                <div className="setup-block">
                  <div className="setup-block__status">
                    <StatusPill status={premiere.status} />
                    <span>{premiere.name} {premiere.version}</span>
                  </div>
                  {premiere.status === 'needsSetup' ? (
                    <>
                      <p>
                        {COPY.firstRun.installThePanelForThisWindows}</p>
                      <Button
                        variant="primary"
                        loading={installing}
                        onClick={() => void installBridge()}
                      >
                        <MonitorUp size={16} strokeWidth={1.75} aria-hidden="true" />
                        {COPY.firstRun.installPremiereBridge}</Button>
                    </>
                  ) : (
                    <Banner kind="success" title={COPY.firstRun.bridgeReady}>
                      {setupInfo.premiereReady || COPY.firstRun.restartPremiereProIfItWas}
                    </Banner>
                  )}
                </div>
              ) : (
                <Banner kind="info">
                  {COPY.firstRun.premiereProWasNotFoundYou}</Banner>
              )}
            </Card>

            <Card
              title={COPY.firstRun.daVinciResolveStudio}
              help={COPY.firstRun.resolveNeedsExternalScriptingTurnedOn}
            >
              {resolve ? (
                <div className="setup-block">
                  <div className="setup-block__status">
                    <StatusPill status={resolve.status} />
                    <span>{resolve.name} {resolve.version}</span>
                  </div>
                  <p>
                    {COPY.firstRun.inResolveOpen}{' '}
                    <code className="path-hint">
                      {setupInfo.resolveScripting ||
                        COPY.firstRun.preferencesSystemGeneralExternalScriptingUsing}
                    </code>{' '}
                    {COPY.firstRun.andChoose}<strong>{COPY.firstRun.local}</strong>{COPY.firstRun.thenCheckAgain}</p>
                  <Button
                    variant="secondary"
                    loading={checking}
                    onClick={() => void checkResolve()}
                  >
                    <CheckCircle2 size={16} strokeWidth={1.75} aria-hidden="true" />
                    {COPY.firstRun.reCheckResolveScripting}</Button>
                </div>
              ) : (
                <Banner kind="info">
                  {COPY.firstRun.daVinciResolveStudioWasNotFound}</Banner>
              )}
            </Card>
          </div>
        ) : null}

        {step === 3 ? (
          <Card
            title={COPY.firstRun.languageModels}
            help={COPY.firstRun.modelsAreSeparateDownloadsWithTheir}
          >
            <SegmentedControl
              label={COPY.firstRun.downloadMode}
              value={mode}
              options={[
                { value: 'auto', label: COPY.firstRun.auto },
                { value: 'manual', label: COPY.firstRun.manual },
              ]}
              onChange={setMode}
              disabled={downloading !== null}
            />
            <p className="wizard__meta">
              {mode === 'auto'
                ? `Downloads the recommended packs (${formatBytes(totalBytes)}).`
                : COPY.firstRun.tickThePacksYouNeedEach}
            </p>
            <div className="pack-picker">
              {speechPacks.map((pack) => {
                const size = pack.files.reduce((sum, file) => sum + file.size, 0);
                const isInstalled = installedIds.has(pack.id);
                const isSelected = mode === 'auto' ? autoIds.has(pack.id) : selected.has(pack.id);
                const download = progress[pack.id];
                const sharedRuntime =
                  pack.kind === 'vad' ||
                  pack.languages.length === 0 ||
                  (pack.languages.length === 1 && pack.languages[0] === 'shared');
                const languageCount = pack.languages.length;
                return (
                  <div className="pack-picker__row" key={pack.id}>
                    <Toggle
                      label={`${pack.name} · ${formatBytes(size)}`}
                      checked={isSelected || isInstalled}
                      disabled={isInstalled || mode === 'auto' || downloading !== null}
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
                      {sharedRuntime
                        ? COPY.firstRun.sharedRuntime
                        : `${languageCount} ${languageCount === 1 ? 'language' : 'languages'}`}
                    </span>
                    <details className="pack-picker__licence">
                      <summary>{COPY.firstRun.licenceText}{pack.license.name}</summary>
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
                      <span className="status-pill status-pill--success">{COPY.firstRun.installed}</span>
                    ) : null}
                    {errors[pack.id] ? (
                      <Banner kind="error" title={`${pack.name} failed`}>
                        {errors[pack.id]}
                      </Banner>
                    ) : null}
                  </div>
                );
              })}
            </div>
            {downloading ? (
              <Banner kind="info" title={COPY.firstRun.keepThisWindowOpen}>
                {COPY.firstRun.downloadsResumeWhereTheyStoppedAfter}</Banner>
            ) : null}
          </Card>
        ) : null}

        {step === 4 ? (
          <Card>
            <div className="wizard__welcome">
              <CheckCircle2 size={44} strokeWidth={1.5} aria-hidden="true" />
              <h2>{COPY.firstRun.youAreSet}</h2>
              <p>
                {COPY.firstRun.openASequenceInYourHost}</p>
            </div>
          </Card>
        ) : null}
      </div>

      <footer className="wizard__actions">
        <div className="wizard__actions-left">
          {step > 0 && step < 4 ? (
            <Button variant="ghost" onClick={() => setStep(step - 1)}>
              {COPY.firstRun.back}</Button>
          ) : null}
        </div>
        <div className="wizard__actions-right">
          {step === 0 ? (
            <Button variant="primary" onClick={() => continueFrom(1)}>
              {COPY.firstRun.continue}<ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 1 ? (
            <Button variant="primary" onClick={() => continueFrom(2)}>
              {COPY.firstRun.continue}<ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 2 ? (
            <Button variant="primary" onClick={() => continueFrom(3)}>
              {COPY.firstRun.continue}<ArrowRight size={16} strokeWidth={1.75} aria-hidden="true" />
            </Button>
          ) : null}
          {step === 3 ? (
            <>
              <Button
                variant="ghost"
                disabled={downloading !== null}
                onClick={() => {
                  setErrors({});
                  setStep(4);
                }}
              >
                {COPY.firstRun.skipForNow}</Button>
              {hasErrors ? (
                <Button
                  variant="secondary"
                  disabled={downloading !== null}
                  onClick={() => void downloadModels()}
                >
                  {COPY.firstRun.retryFailed}</Button>
              ) : null}
              <Button
                variant="primary"
                loading={downloading !== null}
                onClick={() => {
                  if (hasErrors) setStep(4);
                  else void downloadModels();
                }}
              >
                <DownloadCloud size={16} strokeWidth={1.75} aria-hidden="true" />
                {hasErrors
                  ? COPY.firstRun.continue2
                  : mode === 'auto'
                    ? COPY.firstRun.downloadAndContinue
                    : COPY.firstRun.downloadSelected}
              </Button>
            </>
          ) : null}
          {step === 4 ? (
            <Button variant="primary" onClick={() => void finish()}>
              {COPY.firstRun.openHome}</Button>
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


