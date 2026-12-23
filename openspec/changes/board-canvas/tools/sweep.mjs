/**
 * Every page and panel of the canvas on the made-up Board (fake-board.mjs), in headless Edge: a
 * picture at 1440 and 390, and at 1440, 768, 390 and 375 a measure of what runs out of the window,
 * text under 12px and controls without a spoken name. Then keyboard focus and reduced motion.
 * usage: node sweep.mjs <dist/webview> <out dir>
 */
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { freePort, openEdge, sleep } from './edge.mjs';

const [dist, out] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
const here = path.dirname(fileURLToPath(import.meta.url));
const port = await freePort();
const server = spawn(process.execPath, [path.join(here, 'fake-board.mjs'), dist, String(port)], {
  stdio: ['ignore', 'pipe', 'inherit'],
  windowsHide: true,
});
await new Promise((resolve) => server.stdout.once('data', resolve));
const url = `http://127.0.0.1:${port}/canvas.html`;

/** Runs in the page. */
function measure() {
  const wide = window.innerWidth;
  const clipped = (node) => {
    for (let up = node.parentElement; up && up !== document.body; up = up.parentElement) {
      // The canvas is moved about: its boxes may stand outside the window.
      if (up.matches('.board-canvas, .xterm')) return true;
      const x = getComputedStyle(up).overflowX;
      if ((x === 'auto' || x === 'scroll') && up.getBoundingClientRect().right <= wide + 1)
        return true;
    }
    return false;
  };
  const name = (node) =>
    node.tagName.toLowerCase() + '.' + String(node.getAttribute('class') ?? '').slice(0, 60);
  const overflow = new Set();
  const small = new Set();
  const nameless = new Set();
  for (const node of document.body.querySelectorAll('*')) {
    if (!node.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) continue;
    const box = node.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) continue;
    if ((box.right > wide + 1 || box.left < -1) && !node.closest('svg') && !clipped(node))
      overflow.add(name(node));
    const own = [...node.childNodes].some(
      (c) => c.nodeType === 3 && c.textContent.trim().length > 1,
    );
    const size = parseFloat(getComputedStyle(node).fontSize);
    if (own && size < 12 && box.width > 2 && !node.closest('.cv-world, .xterm, svg'))
      small.add(`${size}px ${name(node)} "${node.textContent.trim().slice(0, 24)}"`);
    if (
      node.matches('button, a[href], input, select, textarea') &&
      !node.getAttribute('aria-label') &&
      !node.getAttribute('aria-labelledby') &&
      !node.getAttribute('title') &&
      !node.textContent.trim() &&
      !node.labels?.length &&
      !node.getAttribute('placeholder') &&
      !node.closest('[aria-hidden=true]')
    )
      nameless.add(name(node));
  }
  return {
    page: document.documentElement.scrollWidth - wide,
    overflow: [...overflow].slice(0, 8),
    small: [...small].slice(0, 8),
    nameless: [...nameless].slice(0, 8),
  };
}

/** A session of the Board's, not a conductor. */
const session = `[...document.querySelectorAll('.cv-face')].find((n) => n.getAttribute('aria-label')?.startsWith('Sửa kéo'))`;
const findings = [];
const page = await openEdge(url);
const press = (expression) =>
  page.js(`(() => { const n = ${expression}; n?.click(); return Boolean(n); })()`);
const all = (selector) =>
  page.js(
    `[...document.querySelectorAll(${JSON.stringify(selector)})].map((n) => n.getAttribute('aria-label') || n.innerText.trim())`,
  );
const nth = (selector, index) => `document.querySelectorAll(${JSON.stringify(selector)})[${index}]`;
const escape = async () => {
  await page.js('document.activeElement?.blur()');
  await page.key({ key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await sleep(300);
};
let width = 1440;
const look = async (label) => {
  await sleep(700);
  if (width === 1440 || width === 390) await page.shot(path.join(out, `${label}-${width}.png`));
  const found = await page.js(`(${measure})()`);
  if (found.page > 0 || found.overflow.length + found.small.length + found.nameless.length > 0)
    findings.push({ label, width, ...found });
};
const tabs = async (scope, label) => {
  const names = await all(`${scope} [role=tab]`);
  for (const index of names.keys()) {
    if (!(await press(nth(`${scope} [role=tab]`, index)))) break;
    await look(`${label}-tab${index + 1}`);
  }
};
const fresh = async () => {
  await page.js('localStorage.clear()');
  await page.navigate();
  await sleep(2500);
};

for (const size of [
  [1440, 900],
  [390, 844],
  [768, 1024],
  [375, 812],
]) {
  width = size[0];
  await page.size(...size);
  await fresh();
  await look('canvas');
  const rail = await all('.cv-rail button');
  for (const [index, label] of rail.entries()) {
    await fresh();
    await press(nth('.cv-rail button', index));
    const slug = `rail-${String(index + 1).padStart(2, '0')}`;
    if (width === 1440) console.log(slug, label);
    await look(slug);
    await tabs('.cv-main', slug);
    if (label === 'Nhạc trưởng') {
      await press(`document.querySelector('.cv-conductors button')`);
      await look('conductor');
      const views = await all('.cv-conductor .tabs.view button');
      for (const view of views.keys()) {
        await press(nth('.cv-conductor .tabs.view button', view));
        await look(`conductor-tab${view + 1}`);
      }
      await fresh();
      await press(nth('.cv-rail button', index));
      for (const [slug, words] of [
        ['conductor-limits', 'Hạn mức'],
        ['conductor-sessions', 'Phiên khác'],
        ['conductor-search', 'Tìm'],
        ['conductor-new', 'Thêm nhạc trưởng'],
      ]) {
        await sleep(800);
        const found = await press(
          `[...document.querySelectorAll('.cv-conductor button')].find((n) => (n.getAttribute('aria-label') || n.innerText.trim()) === '${words}')`,
        );
        if (!found) console.log('not found', words, width);
        else await look(slug);
        await fresh();
        await press(nth('.cv-rail button', index));
      }
    }
  }
  await fresh();
  await press(session);
  await look('session');
  await tabs('.company-drawer', 'session');
  await escape();
  await fresh();
  await page.key({ key: 'k', code: 'KeyK', windowsVirtualKeyCode: 75, modifiers: 2 });
  await look('palette');
  await fresh();
  await page.js(
    `(() => { const f = ${session}; f?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 200, clientY: 200 })); })()`,
  );
  await look('menu');
}

// Keyboard: the first stops of Tab must show where they are.
width = 1440;
await page.size(1440, 900);
await fresh();
const stops = [];
for (let i = 0; i < 30; i += 1) {
  await page.key({ key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
  stops.push(
    await page.js(
      `(() => { const n = document.activeElement; const s = getComputedStyle(n); const seen = s.outlineStyle !== 'none' || s.boxShadow !== 'none'; return (seen ? '' : 'NO-FOCUS-RING ') + (n.getAttribute('aria-label') || n.innerText || n.tagName).slice(0, 40); })()`,
    ),
  );
}
console.log('tab stops', JSON.stringify(stops));
await page.cdp('Emulation.setEmulatedMedia', {
  features: [{ name: 'prefers-reduced-motion', value: 'reduce' }],
});
await fresh();
console.log(
  'moving under reduced motion',
  await page.js(
    `document.getAnimations().filter((a) => a.playState === 'running' && a.effect.getComputedTiming().activeDuration > 100).map((a) => a.animationName || a.transitionProperty).join(' ')`,
  ),
);
console.log('findings', findings.length);
for (const finding of findings) console.log(JSON.stringify(finding));
console.log('page errors', page.errors.length, [...new Set(page.errors)].join('\n'));
await page.close();
server.kill();
