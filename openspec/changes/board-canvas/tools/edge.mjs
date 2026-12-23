/** One headless Edge page over the devtools protocol: nothing is ever shown on the screen. */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export const freePort = () =>
  new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });

/** An address may carry the Board's token. */
const redacted = (text) => text.replace(/token=[\w-]+/g, 'token=…');

/** Opens `url`; `errors` gathers what the page throws or logs as an error. */
export async function openEdge(url, { width = 1440, height = 900 } = {}) {
  const port = await freePort();
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'canvas-edge-'));
  const edge = spawn(
    'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    [
      '--headless=new',
      '--disable-gpu',
      '--no-first-run',
      '--hide-scrollbars',
      '--user-data-dir=' + profile,
      '--remote-debugging-port=' + port,
      'about:blank',
    ],
    { stdio: 'ignore', windowsHide: true },
  );
  let page;
  for (let i = 0; i < 80 && !page; i += 1) {
    await sleep(250);
    page = await fetch(`http://127.0.0.1:${port}/json`)
      .then((answer) => answer.json())
      .then((pages) => pages.find((entry) => entry.type === 'page'))
      .catch(() => undefined);
  }
  if (!page) {
    edge.kill();
    throw new Error('headless Edge did not start');
  }
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve) => (socket.onopen = resolve));
  const waiting = new Map();
  const errors = [];
  let id = 0;
  const cdp = (method, params = {}) =>
    new Promise((resolve) => {
      waiting.set(++id, resolve);
      socket.send(JSON.stringify({ id, method, params }));
    });
  socket.onmessage = ({ data }) => {
    const { id: answered, method, params, result, error } = JSON.parse(data);
    waiting.get(answered)?.(result ?? { error });
    waiting.delete(answered);
    if (method === 'Runtime.exceptionThrown') {
      const { exception, text } = params.exceptionDetails;
      errors.push(redacted(exception?.description ?? text).slice(0, 600));
    } else if (method === 'Runtime.consoleAPICalled' && params.type === 'error')
      errors.push(
        redacted(params.args.map((arg) => arg.value ?? arg.description).join(' ')).slice(0, 400),
      );
    // A Board without conductors refuses their socket; the page asks to find out.
    else if (
      method === 'Log.entryAdded' &&
      params.entry.level === 'error' &&
      !params.entry.text.includes('/ws/orchestra')
    )
      errors.push(redacted(`${params.entry.text} ${params.entry.url ?? ''}`).slice(0, 400));
  };
  const size = (w, h) =>
    cdp('Emulation.setDeviceMetricsOverride', {
      width: w,
      height: h,
      deviceScaleFactor: 1,
      mobile: false,
    });
  for (const domain of ['Runtime', 'Page', 'Log']) await cdp(domain + '.enable');
  await size(width, height);
  await cdp('Page.navigate', { url });
  return {
    cdp,
    size,
    errors,
    navigate: () => cdp('Page.navigate', { url }),
    js: async (expression) => {
      const params = { expression, awaitPromise: true, returnByValue: true };
      const { result, exceptionDetails } = await cdp('Runtime.evaluate', params);
      if (exceptionDetails)
        throw new Error(exceptionDetails.exception?.description?.slice(0, 300) ?? 'script failed');
      return result.value;
    },
    key: async (params) => {
      for (const type of ['keyDown', 'keyUp'])
        await cdp('Input.dispatchKeyEvent', { type, ...params });
    },
    mouse: async (x, y, button = 'left') => {
      for (const type of ['mousePressed', 'mouseReleased'])
        await cdp('Input.dispatchMouseEvent', { type, x, y, button, clickCount: 1 });
    },
    shot: async (file) => {
      const { data } = await cdp('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(file, Buffer.from(data, 'base64'));
    },
    close: async () => {
      await Promise.race([cdp('Browser.close'), sleep(3000)]);
      edge.kill();
    },
  };
}
