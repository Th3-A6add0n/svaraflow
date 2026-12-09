import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import App from './App';
import './tokens.css';
import './app.css';
import './design.css';
import './screens.css';

const container = document.getElementById('root');
if (!container) {
  throw new Error('Root element not found');
}

async function start() {
  if (import.meta.env.DEV && window.location.pathname === '/gallery') {
    const { Gallery } = await import('./Gallery');
    createRoot(container!).render(
      <StrictMode>
        <Gallery />
      </StrictMode>,
    );
    return;
  }
  if (import.meta.env.DEV && window.location.pathname === '/preview-gallery') {
    const { PreviewGallery } = await import('./PreviewGallery');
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
