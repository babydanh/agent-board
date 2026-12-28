import '@xterm/xterm/css/xterm.css';

import { FitAddon } from '@xterm/addon-fit';
import { Terminal } from '@xterm/xterm';

import type { OrchestraTerminal, OrchestraTerminalPush } from '../../../../core/src/orchestra.js';
import { copyText } from '../../company/clipboard.js';
import { terminalClipboardKey } from '../../company/terminalKeys.js';
import {
  TERMINAL_FONT_SIZE_PX,
  TERMINAL_SCROLLBACK_LINES,
  TERMINAL_THEME,
} from '../../constants.js';
import type { OrchestraClient } from '../client.js';
import { findOrStart, findScreen, typist } from './session.js';

// Nerd fonts come after: only for the signs of a decorated prompt, which the others lack.
const FONT =
  '"Cascadia Mono", Consolas, "MesloLGM Nerd Font Mono", "MesloLGS NF", "DejaVu Sans Mono", Menlo, monospace';

/** Tab and Escape belong to the shell. */
export const LEAVE_KEY = 'F6';

export interface ScreenEvents {
  onFound: (terminal: OrchestraTerminal) => void;
  /** It does not run, or no longer. */
  onOver: (why: string) => void;
}

function draw(box: HTMLElement) {
  const background = getComputedStyle(box).getPropertyValue('--stage').trim();
  const term = new Terminal({
    fontSize: TERMINAL_FONT_SIZE_PX,
    fontFamily: FONT,
    scrollback: TERMINAL_SCROLLBACK_LINES,
    theme: { ...TERMINAL_THEME, background },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.attachCustomKeyEventHandler((event) => {
    // The way out by keyboard, for the page around it.
    if (event.key === LEAVE_KEY) return false;
    const action = terminalClipboardKey(event, term.hasSelection());
    if (action === 'copy') {
      void copyText(term.getSelection());
      term.clearSelection();
    }
    return action === null;
  });
  term.open(box);
  fit.fit();
  return { term, fit };
}

function show(term: Terminal, push: OrchestraTerminalPush, onOver: ScreenEvents['onOver']) {
  if (push.kind === 'ended') return onOver(push.code ? `Đã đóng (mã ${push.code})` : 'Đã đóng');
  if (push.kind === 'screen') term.reset();
  term.write(push.data);
}

/**
 * Draws the shell of a conductor, or of one job of it, in `box`; with `own`, the conductor's
 * Claude Code. The returned function stops drawing; the program stays.
 */
export function openScreen(
  box: HTMLElement,
  client: OrchestraClient,
  id: string,
  { onFound, onOver }: ScreenEvents,
  { focus = true, jobId, own }: { focus?: boolean; jobId?: string; own?: boolean } = {},
): () => void {
  const { term, fit } = draw(box);
  let gone = false;
  let close = () => {};
  const follow = async () => {
    const found = own
      ? await findScreen(client, id)
      : await findOrStart(client, id, term, () => gone, jobId);
    if (gone) return;
    if (!found.ok) return onOver(found.message);
    const terminal = found.data!;
    const { terminalId } = terminal;
    const resize = () =>
      client.request('terminal.resize', { terminalId, cols: term.cols, rows: term.rows });
    onFound(terminal);
    term.onData(typist((data) => client.request('terminal.input', { terminalId, data })));
    term.onResize(() => void resize());
    // First, so the screen comes in this page's width.
    await resize();
    if (gone) return;
    close = client.open(
      'terminal',
      { terminalId },
      (push) => {
        show(term, push, onOver);
        // Also after a lost connection, which may have missed a change.
        if (push.kind === 'screen') void resize();
      },
      (why) => why && onOver(why),
    );
    if (focus) term.focus();
  };
  void follow();
  const resized = new ResizeObserver(() => fit.fit());
  resized.observe(box);
  return () => {
    gone = true;
    resized.disconnect();
    close();
    term.dispose();
  };
}
