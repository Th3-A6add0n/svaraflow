import { AudioLines, Captions, Settings2 } from 'lucide-react';

import { useApp } from '../app-context';
import { Logo } from '../Brand';
import { Banner, Button } from '../ui';

export function Home() {
  const { navigate, sequence, hostConnection, hosts } = useApp();
  const detected = hosts.filter((host) => host.status !== 'unsupported');
  return (
    <main className="content home">
      <section className="home-hero">
        <Logo size={96} className="home-hero__logo" />
        <div>
          <h1 className="page-title">What are we fixing today?</h1>
          <p className="page-subtitle">
            Work directly on{' '}
            {sequence?.name ? `“${sequence.name}”` : 'your timeline'} in Premiere
            Pro or DaVinci Resolve. Everything runs on this machine.
          </p>
        </div>
      </section>

      {!hostConnection.connected ? (
        <Banner
          kind="warning"
          title="No host connected"
          action={
            <Button variant="secondary" onClick={() => navigate('first-run')}>
              Run setup
            </Button>
          }
        >
          Open Premiere Pro or DaVinci Resolve and load a sequence. The tools
          stay clickable, but the run buttons wait for a host.
        </Banner>
      ) : null}

      {detected.length === 0 ? (
        <Banner kind="info" title="No tested host found">
          Install Premiere Pro 26.x or DaVinci Resolve Studio 21.x, then run the
          first-run setup again.
        </Banner>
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
          <span className="home-card__title">Silences</span>
          <span className="home-card__copy">
            Remove quiet gaps and keep the conversation moving. Preview the
            cuts, then apply them in place with a backup.
          </span>
          <span className="home-card__action">Open Silences</span>
        </button>
        <button
          type="button"
          className="home-card"
          onClick={() => navigate('captions-sections')}
        >
          <span className="home-card__icon">
            <Captions size={28} strokeWidth={1.75} />
          </span>
          <span className="home-card__title">Captions</span>
          <span className="home-card__copy">
            Word-by-word captions in the rhythm of the speaker, with a
            transcript you can edit before they land in the timeline.
          </span>
          <span className="home-card__action">Open Captions</span>
        </button>
      </div>

      <div className="home-foot">
        <Button variant="ghost" onClick={() => navigate('settings')}>
          <Settings2 size={16} strokeWidth={1.75} aria-hidden="true" />
          Settings
        </Button>
        <Button variant="ghost" onClick={() => navigate('first-run')}>
          Run first-run setup again
        </Button>
      </div>
    </main>
  );
}
