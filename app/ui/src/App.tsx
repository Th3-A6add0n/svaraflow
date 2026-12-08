import { Logo, Wordmark } from './Brand';

export default function App() {
  return (
    <main className="shell">
      <header className="shell__header">
        <Logo size={32} className="shell__title-logo" />
        <div className="shell__brand">
          <Wordmark className="shell__wordmark" />
          <p className="shell__subtitle">
            Silences and captions for your timeline
          </p>
        </div>
      </header>
      <section className="shell__home">
        <Logo
          size={128}
          className="shell__home-logo"
          alt="SvaraFlow logo"
        />
        <div className="shell__home-copy">
          <h1 className="shell__title">Home</h1>
          <p className="shell__status">Scaffold ready</p>
          <p className="shell__hint">
            The workspace, bridge and analysis screens arrive in later tasks.
          </p>
        </div>
      </section>
    </main>
  );
}
