/**
 * Screenshots of a page in headless Edge over the devtools protocol.
 * usage: node shots.mjs <url> <out dir> <steps.json>
 * steps: [{ size: [w, h], reload?, media?, js?, wait?, shot? }]; the result of each js is printed.
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

const [url, out, stepsFile] = process.argv.slice(2);
const steps = JSON.parse(fs.readFileSync(stepsFile, 'utf8'));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const port = await new Promise((resolve) => {
  const probe = net.createServer().listen(0, '127.0.0.1', () => {
    const { port: free } = probe.address();
    probe.close(() => resolve(free));
  });
});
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
  { stdio: 'ignore' },
);
let page;
for (let i = 0; i < 40 && !page; i += 1) {
  await sleep(250);
  try {
    page = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find(
      (entry) => entry.type === 'page',
    );
  } catch {
    // Not up yet.
  }
}
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve) => (socket.onopen = resolve));
const waiting = new Map();
let id = 0;
const cdp = (method, params = {}) =>
  new Promise((resolve) => {
    waiting.set(++id, resolve);
    socket.send(JSON.stringify({ id, method, params }));
  });
socket.onmessage = ({ data }) => {
  const message = JSON.parse(data);
  waiting.get(message.id)?.(message.result ?? message);
  waiting.delete(message.id);
  if (message.method === 'Runtime.exceptionThrown')
    console.log(
      'PAGE ERROR',
      message.params.exceptionDetails.exception?.description?.slice(0, 600),
    );
  if (message.method === 'Runtime.consoleAPICalled' && message.params.type === 'error')
    console.log(
      'CONSOLE',
      message.params.args
        .map((arg) => arg.value ?? arg.description)
        .join(' ')
        .slice(0, 400),
    );
};
await cdp('Runtime.enable');
await cdp('Page.enable');
try {
  for (const [index, step] of steps.entries()) {
    if (step.size)
      await cdp('Emulation.setDeviceMetricsOverride', {
        width: step.size[0],
        height: step.size[1],
        deviceScaleFactor: 1,
        mobile: false,
      });
    if (step.media) await cdp('Emulation.setEmulatedMedia', { features: step.media });
    if (index === 0 || step.reload) await cdp('Page.navigate', { url });
    if (step.key)
      for (const type of ['keyDown', 'keyUp'])
        await cdp('Input.dispatchKeyEvent', { type, ...step.key });
    if (step.click)
      for (const type of ['mousePressed', 'mouseReleased'])
        await cdp('Input.dispatchMouseEvent', {
          type,
          x: step.click[0],
          y: step.click[1],
          button: step.button ?? 'left',
          clickCount: 1,
        });
    if (step.js) {
      const { result, exceptionDetails } = await cdp('Runtime.evaluate', {
        expression: step.js,
        awaitPromise: true,
        returnByValue: true,
      });
      console.log(
        step.shot ?? index,
        JSON.stringify(exceptionDetails?.exception?.description ?? result?.value),
      );
    }
    await sleep(step.wait ?? 600);
    if (step.shot) {
      const { data } = await cdp('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(path.join(out, step.shot + '.png'), Buffer.from(data, 'base64'));
    }
  }
} finally {
  socket.close();
  edge.kill();
}
