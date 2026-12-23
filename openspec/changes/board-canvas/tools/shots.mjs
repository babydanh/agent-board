/**
 * Screenshots of a page in headless Edge.
 * usage: node shots.mjs <url> <out dir> <steps.json>
 * steps: [{ size: [w, h], reload?, media?, key?, click?, text?, js?, wait?, shot? }]; the result of
 * each js is printed, and so is every error of the page.
 */
import fs from 'node:fs';
import path from 'node:path';

import { openEdge, sleep } from './edge.mjs';

const [url, out, stepsFile] = process.argv.slice(2);
const steps = JSON.parse(fs.readFileSync(stepsFile, 'utf8'));
fs.mkdirSync(out, { recursive: true });
const page = await openEdge(url);
try {
  for (const [index, step] of steps.entries()) {
    if (step.size) await page.size(...step.size);
    if (step.media) await page.cdp('Emulation.setEmulatedMedia', { features: step.media });
    if (step.reload) await page.navigate();
    if (step.reload || index === 0) await sleep(1200);
    if (step.key) await page.key(step.key);
    if (step.click) await page.mouse(...step.click, step.button);
    if (step.text) await page.cdp('Input.insertText', { text: step.text });
    if (step.js) {
      const value = await page.js(step.js).catch((error) => 'FAILED ' + error.message);
      if (value !== undefined && value !== null)
        console.log(step.shot ?? index, JSON.stringify(value));
    }
    await sleep(step.wait ?? 500);
    if (step.shot) await page.shot(path.join(out, step.shot + '.png'));
  }
} finally {
  console.log('page errors', page.errors.length, [...new Set(page.errors)].join('\n'));
  await page.close();
}
