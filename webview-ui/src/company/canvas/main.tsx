import '../../orchestra/fonts.css';
import '../../index.css';
import '@xterm/xterm/css/xterm.css';

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { CanvasApp } from './CanvasApp.js';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <CanvasApp />
  </StrictMode>,
);
