import { AudioLines, Captions, Settings2 } from 'lucide-react';

import { useApp } from '../app-context';
import { Logo } from '../Brand';
import { RunJournalBanner } from '../RunJournalBanner';
import { Banner, Button } from '../ui';
import { COPY, stateCopy } from '../strings';

export function Home() {
  const { navigate, sequence, hostConnection, hosts } = useApp();
  const detected = hosts.filter((host) => host.status !== 'unsupported');
  return (
    <main className="content home">
      <section className="home-hero">
        <Logo size={96} className="home-hero__logo" />
        <div>
          <h1 className="page-title">{COPY.home.whatAreWeFixingToday}</h1>
          <p className="page-subtitle">
            {COPY.home.workDirectlyOn}{' '}
            {sequence?.name ? `“${sequence.name}”` : COPY.home.yourTimeline} {COPY.home.inPremiereProOrDaVinciResolve}</p>
        </div>
      </section>

      <RunJournalBanner />

      {!hostConnection.connected ? (
        <Banner
          kind="warning"
          title={COPY.home.noHostConnected}
          action={
            <Button variant="secondary" onClick={() => navigate('first-run')}>
              {COPY.home.runSetup}</Button>
          }
        >
          {stateCopy('noHost')}</Banner>
      ) : null}

      {detected.length === 0 ? (
        <Banner kind="info" title={COPY.home.noTestedHostFound}>
          {COPY.home.installPremierePro26XOr}</Banner>
      ) : null}

      <div className="home-cards">
        <button
          type="button"
          className="home-card"
          onClick={() => navigate('silences-sections')}
        >
          <span className="home-card__icon">
            <AudioLines size={28} strokeWidth={1.75} />
          </span>
          <span className="home-card__title">{COPY.home.silences}</span>
          <span className="home-card__copy">
            {COPY.home.removeQuietGapsAndKeepThe}</span>
          <span className="home-card__action">{COPY.home.openSilences}</span>
        </button>
        <button
          type="button"
          className="home-card"
          onClick={() => navigate('captions-sections')}
        >
          <span className="home-card__icon">
            <Captions size={28} strokeWidth={1.75} />
          </span>
          <span className="home-card__title">{COPY.home.captions}</span>
          <span className="home-card__copy">
            {COPY.home.wordByWordCaptionsInThe}</span>
          <span className="home-card__action">{COPY.home.openCaptions}</span>
        </button>
      </div>

      <div className="home-foot">
        <Button variant="ghost" onClick={() => navigate('settings')}>
          <Settings2 size={16} strokeWidth={1.75} aria-hidden="true" />
          {COPY.home.settings}</Button>
        <Button variant="ghost" onClick={() => navigate('first-run')}>
          {COPY.home.runFirstRunSetupAgain}</Button>
      </div>
    </main>
  );
}
