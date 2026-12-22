import './fonts.css';
import './orchestra.css';

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App.js';
import { OrchestraClient } from './client.js';
import { ClientContext } from './hooks.js';

/** The token comes with the page URL or, once the server has set it, in a cookie. */
function socketUrl(): string {
  const url = new URL('/ws/orchestra', window.location.href);
  url.protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const token = new URLSearchParams(window.location.search).get('token');
  if (token) url.searchParams.set('token', token);
  return url.href;
}

const client = new OrchestraClient(() => new WebSocket(socketUrl()));
client.connect();

// The app may sit in the tray for hours: nothing moves while nobody looks.
const rest = () => document.documentElement.classList.toggle('away', document.hidden);
document.addEventListener('visibilitychange', rest);
rest();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ClientContext value={client}>
      <App />
    </ClientContext>
  </StrictMode>,
);
