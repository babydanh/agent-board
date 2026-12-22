import '@xterm/xterm/css/xterm.css';

import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Terminal } from '@xterm/xterm';
import { useEffect, useRef, useState } from 'react';

import { TERMINAL_WS_PREFIX } from '../../../../core/src/constants.js';
import { encodeTerminalFrame, parseServerFrame } from '../../../../core/src/terminalFrames.js';
import {
  TERMINAL_FONT_SIZE_PX,
  TERMINAL_SCROLLBACK_LINES,
  TERMINAL_THEME,
} from '../../constants.js';
import { serverToken } from '../../transport/serverToken.js';
import { shouldOpenHistory } from './cloudHistoryTrigger.js';
import { registerCloudInput } from './cloudInput.js';
import { exitScreen } from './cloudTerminalExit.js';
import {
  CLOUD_TERMINAL_RETRY_DELAYS_MS,
  type CloudTerminalEnd,
  isRecoverableEnd,
  planReconnect,
  resetReconnects,
} from './cloudTerminalReopen.js';
import { keepWheelOutOfSession } from './cloudWheel.js';

/** xterm's own default stack starts with Courier New, which is thin and uneven on Windows; these ship with the OS. */
const TERMINAL_FONT_FAMILY = '"Cascadia Mono", Consolas, "DejaVu Sans Mono", Menlo, monospace';
/**
 * The size goes to the machine only once the frame stopped changing for this long. Every resize redraws tmux and makes
 * Claude repaint its whole screen; a drawer sliding open used to send one per animation frame and left the screen torn.
 */
const RESIZE_SETTLE_MS = 150;

/** connecting: no screen yet. live: the session is shown. retrying: lost, reconnecting by itself. ended: needs the reader. */
type Phase = 'connecting' | 'live' | 'retrying' | 'ended';
interface View {
  readonly phase: Phase;
  /** What the reader is told: why it ended, or what is being waited for. */
  readonly note: string;
  /** Epoch ms the current wait started; the overlay counts the seconds from it. */
  readonly since: number;
}

/**
 * One cloud tmux session, live. The board server holds a local PTY running
 * `instabox ssh <machine> -- tmux attach`; this connects to it over the same
 * token- and Origin-checked `/terminal/:id` socket local agents use. Bytes flow
 * only while this component is mounted: closing it detaches (tmux and the agent
 * keep running on the machine). Until the session's screen arrives, and whenever
 * it is lost, an overlay says what is happening instead of a blank pane.
 */
export function CloudTerminal({
  terminalId,
  label,
  onClose,
  fill = false,
  onHistory,
  historyBusy = false,
  onRestart,
  restartBusy = false,
  onReopen,
}: {
  terminalId: number;
  label: string;
  /** Closes the terminal; omitted where the surrounding drawer has its own close. */
  onClose?: () => void;
  fill?: boolean;
  /** Opens the locally scrolled scrollback (see CloudHistory); no button when omitted. */
  onHistory?: () => void;
  historyBusy?: boolean;
  onRestart?: () => void;
  restartBusy?: boolean;
  /** Attaches a fresh terminal to the same session: the board lost this one (its ssh ended or the board restarted). */
  onReopen?: () => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [view, setView] = useState<View>(() => ({
    phase: 'connecting',
    note: 'Đang nối tới máy…',
    since: Date.now(),
  }));
  // The socket handlers run once per socket and must call the current prop; how many tries are left is kept per
  // terminal in cloudTerminalReopen, since every reconnect mounts a new view.
  const reopen = useRef(onReopen);
  reopen.current = onReopen;
  // The terminal effect runs once per socket; the wheel handler inside it must see the current props and cooldown.
  const historyAsk = useRef({ onHistory, busy: historyBusy, lastOpenedAt: null as number | null });
  historyAsk.current.onHistory = onHistory;
  historyAsk.current.busy = historyBusy;

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const term = new Terminal({
      fontSize: TERMINAL_FONT_SIZE_PX,
      fontFamily: TERMINAL_FONT_FAMILY,
      scrollback: TERMINAL_SCROLLBACK_LINES,
      theme: TERMINAL_THEME,
      convertEol: false,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(element);
    keepWheelOutOfSession(term);
    // The default DOM renderer repaints thousands of nodes per scroll or TUI redraw; WebGL draws on the GPU.
    // Without WebGL (or after the context is lost) xterm keeps drawing with its DOM renderer.
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => webgl.dispose());
      term.loadAddon(webgl);
    } catch {
      // keep the DOM renderer
    }
    fit.fit();

    const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
    const query = serverToken ? `?token=${encodeURIComponent(serverToken)}` : '';
    const socket = new WebSocket(
      `${protocol}//${window.location.host}${TERMINAL_WS_PREFIX}/${terminalId}${query}`,
    );
    let sent = { cols: 0, rows: 0 };
    const sendSize = (): void => {
      if (
        socket.readyState !== WebSocket.OPEN ||
        (sent.cols === term.cols && sent.rows === term.rows)
      )
        return;
      sent = { cols: term.cols, rows: term.rows };
      socket.send(encodeTerminalFrame({ type: 'resize', cols: term.cols, rows: term.rows }));
    };
    let liveSince: number | null = null;
    const showLive = (): void => {
      if (liveSince !== null) return;
      liveSince = Date.now();
      setView({ phase: 'live', note: '', since: liveSince });
    };
    let finished = false;
    let retryTimer = 0;
    // An ssh exit is followed by the socket closing: only the first end of this terminal counts.
    const finish = (end: CloudTerminalEnd, reason: string): void => {
      if (finished) return;
      finished = true;
      const now = Date.now();
      const wait = reopen.current
        ? planReconnect(terminalId, end, liveSince === null ? 0 : now - liveSince)
        : null;
      if (wait === null) {
        const gaveUp = isRecoverableEnd(end)
          ? ` Đã tự nối lại ${CLOUD_TERMINAL_RETRY_DELAYS_MS.length} lần không được.`
          : '';
        setView({ phase: 'ended', note: `${reason}${gaveUp}`, since: now });
        return;
      }
      setView({ phase: 'retrying', note: reason, since: now });
      retryTimer = window.setTimeout(() => reopen.current?.(), wait);
    };

    socket.onopen = () => {
      setView((current) =>
        current.phase === 'connecting' ? { ...current, note: 'Đang vào phiên tmux…' } : current,
      );
      sendSize();
    };
    socket.onmessage = (event: MessageEvent) => {
      const frame = parseServerFrame(String(event.data));
      if (!frame) return;
      if (frame.type === 'replay') {
        // The snapshot was laid out at the board's PTY size (it says which): written into a pane of another size its
        // lines break in the wrong places, the torn screen readers saw. Paint it at its own size like the share viewer,
        // then fit the pane and let tmux redraw at the real one. The PTY has the snapshot's size now (another tab may
        // have set it), so that is what tmux was last "sent": a pane of another size sends its own.
        term.reset();
        term.resize(frame.cols, frame.rows);
        sent = { cols: frame.cols, rows: frame.rows };
        term.write(frame.data, () => {
          fit.fit();
          sendSize();
        });
        if (frame.data !== '') showLive();
      } else if (frame.type === 'output') {
        term.write(frame.data);
        showLive();
      } else {
        const reason = `Phiên SSH đã đóng (mã ${frame.exitCode}).`;
        // xterm parses writes later: ssh's last words (why it failed) come right before its exit, so the screen is
        // read in the callback of a write queued behind them (an attribute reset that draws nothing), or they are lost.
        term.write('\x1b[0m', () => {
          const buffer = term.buffer.active;
          const lines = Array.from(
            { length: buffer.length },
            (_, row) => buffer.getLine(row)?.translateToString(true) ?? '',
          );
          term.reset();
          term.write(exitScreen(lines, `${reason} Agent trên máy vẫn chạy trong tmux.`));
        });
        finish({ kind: 'exited', exitCode: frame.exitCode }, reason);
      }
    };
    socket.onclose = (event: CloseEvent) => {
      if (event.code === 1000) return;
      finish(
        { kind: 'closed', code: event.code },
        `Mất kết nối terminal (${event.code}${event.reason ? `: ${event.reason}` : ''}).`,
      );
    };
    const input = term.onData((data) => {
      if (socket.readyState === WebSocket.OPEN)
        socket.send(encodeTerminalFrame({ type: 'input', data }));
    });
    // The composer types into this session through the same socket.
    const unregister = registerCloudInput(terminalId, (data) => {
      if (socket.readyState !== WebSocket.OPEN) return false;
      socket.send(encodeTerminalFrame({ type: 'input', data }));
      return true;
    });
    // The pane follows its frame every animation frame; the machine is told the size once it settles.
    let fitFrame = 0;
    let settle = 0;
    const observer = new ResizeObserver(() => {
      if (fitFrame === 0) {
        fitFrame = requestAnimationFrame(() => {
          fitFrame = 0;
          fit.fit();
        });
      }
      window.clearTimeout(settle);
      settle = window.setTimeout(sendSize, RESIZE_SETTLE_MS);
    });
    observer.observe(element);
    // Scrolling up past the first line the live view holds opens the machine's scrollback instead of stopping dead.
    const onWheel = (event: WheelEvent): void => {
      const ask = historyAsk.current;
      const now = Date.now();
      if (
        !ask.onHistory ||
        !shouldOpenHistory({
          deltaY: event.deltaY,
          viewportY: term.buffer.active.viewportY,
          busy: ask.busy,
          lastOpenedAt: ask.lastOpenedAt,
          now,
        })
      )
        return;
      ask.lastOpenedAt = now;
      ask.onHistory();
    };
    // Capture phase: xterm handles the wheel on its own element and stops it there, so a bubbling listener never sees it.
    element.addEventListener('wheel', onWheel, { passive: true, capture: true });

    return () => {
      element.removeEventListener('wheel', onWheel, { capture: true });
      window.clearTimeout(retryTimer);
      window.clearTimeout(settle);
      cancelAnimationFrame(fitFrame);
      observer.disconnect();
      unregister();
      input.dispose();
      socket.close(1000);
      term.dispose();
    };
  }, [terminalId]);

  const reconnectNow = onReopen
    ? (): void => {
        resetReconnects(terminalId);
        onReopen();
      }
    : undefined;

  return (
    // `fill`: in the detail drawer the terminal takes all the height it is given, not a fixed 420px.
    <section
      className={`flex flex-col rounded border border-hairline bg-well ${fill ? 'min-h-0 flex-1' : 'min-h-[420px]'}`}
    >
      <header className="flex items-center justify-between gap-2 border-b border-hairline px-3 py-2">
        <span className="min-w-0 shrink truncate font-mono text-sm text-text-primary" title={label}>
          {label}
        </span>
        <span className="min-w-0 flex-1 truncate text-xs text-text-muted">
          {view.phase === 'live'
            ? 'Thoát khung không tắt agent. Thoát tmux: Ctrl+B rồi D.'
            : PHASE_TITLE[view.phase]}
        </span>
        {onHistory && (
          <button
            type="button"
            disabled={historyBusy}
            className="company-btn company-btn-sm company-btn-ghost shrink-0 whitespace-nowrap"
            onClick={onHistory}
            title="Tải lịch sử một lần rồi cuộn trên máy bạn, không trễ"
          >
            {historyBusy ? 'Đang tải…' : 'Lịch sử'}
          </button>
        )}
        <MoreMenu onReconnect={reconnectNow} onRestart={onRestart} restartBusy={restartBusy} />
        {onClose && (
          <button
            type="button"
            className="company-btn company-btn-sm company-btn-ghost shrink-0 whitespace-nowrap"
            onClick={onClose}
          >
            Đóng
          </button>
        )}
      </header>
      <div className="relative flex min-h-0 flex-1 flex-col">
        <div ref={host} className="min-h-0 flex-1 p-1" />
        {view.phase !== 'live' && <TerminalOverlay view={view} onReconnect={reconnectNow} />}
      </div>
    </section>
  );
}

const PHASE_TITLE: Record<Phase, string> = {
  connecting: 'Đang nối…',
  live: '',
  retrying: 'Mất kết nối, đang tự nối lại…',
  ended: 'Đã ngắt kết nối.',
};

/** Seconds since `since`, ticking once a second while `ticking`. */
function useElapsedSeconds(since: number, ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [since, ticking]);
  return Math.max(0, Math.floor((now - since) / 1000));
}

/**
 * What covers the pane while there is no live screen: the wait and its seconds, or why it stopped and one way back.
 * Before the first screen there is nothing to read, so it dims the pane; after a drop it sits at the bottom, clear of
 * ssh's last lines at the top, which say why.
 */
function TerminalOverlay({ view, onReconnect }: { view: View; onReconnect?: () => void }) {
  const waiting = view.phase === 'connecting' || view.phase === 'retrying';
  const seconds = useElapsedSeconds(view.since, waiting);
  const place = view.phase === 'connecting' ? 'items-center bg-well/80' : 'items-end';
  return (
    <div
      className={`pointer-events-none absolute inset-0 flex justify-center p-4 ${place}`}
      role="status"
      aria-live="polite"
    >
      <div className="pointer-events-auto flex max-w-md flex-col items-center gap-2 rounded border border-hairline bg-well px-4 py-3 text-center text-sm text-text-primary shadow-lg">
        {waiting ? (
          <>
            <span>
              {view.phase === 'retrying' ? `${view.note} Đang tự nối lại…` : view.note}{' '}
              <span className="text-text-muted">{seconds} giây</span>
            </span>
            <span className="text-xs text-text-muted">
              Máy đang ngủ thì mất 1–2 phút. Agent trên máy vẫn chạy trong tmux.
            </span>
          </>
        ) : (
          <>
            <span>{view.note}</span>
            <span className="text-xs text-text-muted">Agent trên máy vẫn chạy trong tmux.</span>
            {onReconnect && (
              <button type="button" className="company-btn company-btn-sm" onClick={onReconnect}>
                Nối lại
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}

/** The rarer actions behind one "⋯": reconnecting by hand and restarting Claude, so the header keeps two buttons. */
function MoreMenu({
  onReconnect,
  onRestart,
  restartBusy,
}: {
  onReconnect?: () => void;
  onRestart?: () => void;
  restartBusy: boolean;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (event: PointerEvent): void => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent): void => {
      if (event.key === 'Escape') setOpen(false);
    };
    document.addEventListener('pointerdown', away);
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', escape);
    };
  }, [open]);
  if (!onReconnect && !onRestart) return null;
  const pick = (action: () => void) => () => {
    setOpen(false);
    action();
  };
  return (
    <div ref={root} className="relative shrink-0">
      <button
        type="button"
        className="company-btn company-btn-sm company-btn-ghost whitespace-nowrap"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label="Thêm thao tác"
        title="Thêm thao tác"
        onClick={() => setOpen((current) => !current)}
      >
        ⋯
      </button>
      {open && (
        <div
          role="menu"
          className="absolute right-0 top-full z-20 mt-1 flex flex-col whitespace-nowrap rounded border border-hairline bg-well py-1 text-sm shadow-lg"
        >
          {onReconnect && (
            <button
              type="button"
              role="menuitem"
              className="px-3 py-1.5 text-left text-text-primary hover:bg-hairline"
              onClick={pick(onReconnect)}
              title="Mở lại kết nối tới phiên này (agent trên máy vẫn chạy trong tmux)"
            >
              Nối lại ngay
            </button>
          )}
          {onRestart && (
            <button
              type="button"
              role="menuitem"
              disabled={restartBusy}
              className="px-3 py-1.5 text-left text-text-primary hover:bg-hairline disabled:opacity-50"
              onClick={pick(onRestart)}
              title="Tắt Claude rồi mở lại đúng hội thoại cũ (dùng khi màn hình đen hoặc đứng)"
            >
              {restartBusy ? 'Đang chạy lại Claude…' : 'Chạy lại Claude…'}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
