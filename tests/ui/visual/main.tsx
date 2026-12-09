import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import App from '../../../app/ui/src/App';
import { setBridge } from '../../../app/ui/src/bridge';
import '../../../app/ui/src/tokens.css';
import '../../../app/ui/src/app.css';
import '../../../app/ui/src/design.css';
import '../../../app/ui/src/screens.css';
import { MockBridge } from '../mock-bridge';

setBridge(new MockBridge());

const container = document.getElementById('root');
if (!container) throw new Error('Root element not found');

async function start() {
  const path = window.location.pathname;
  if (path === '/gallery') {
    const { Gallery } = await import('../../../app/ui/src/Gallery');
    createRoot(container!).render(
      <StrictMode>
        <Gallery />
      </StrictMode>,
    );
    return;
  }
  if (path === '/preview-gallery') {
    const { PreviewGallery } = await import('../../../app/ui/src/PreviewGallery');
    createRoot(container!).render(
      <StrictMode>
        <PreviewGallery />
      </StrictMode>,
    );
    return;
  }
  createRoot(container!).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void start();
