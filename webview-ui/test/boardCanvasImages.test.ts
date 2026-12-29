import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { Orchestra } from '../../core/src/orchestra.js';
import { conductorItem } from '../src/company/canvas/canvasModel.js';
import { Tile } from '../src/company/canvas/Tile.js';
import { ClientContext } from '../src/orchestra/hooks.js';
import { connect } from './orchestra/support.js';

const nothing = () => {};
const project: Orchestra = {
  id: 'shop',
  name: 'LamThem',
  folder: '/w',
  look: 0,
  state: 'idle',
  jobs: [],
  chat: [],
};

const tile = () =>
  createElement(Tile, {
    face: conductorItem(project, null).face,
    orchestra: project,
    box: { x: 0, y: 0, width: 424, height: 480 },
    readOnly: false,
    folded: false,
    framed: false,
    live: false,
    follow: false,
    onLive: nothing,
    onWide: nothing,
    onFold: nothing,
    onOpen: nothing,
    onHalt: nothing,
    onToggle: nothing,
    onAct: () => Promise.resolve(''),
    onGrab: nothing,
  });

/** Whoever takes images looks for the form around its own mark (`MessageBox`). */
const takesImages = (html: string) => /<form(?:(?!<\/form>).)*class="imageNote"/s.test(html);

describe('images on the canvas', () => {
  it('TC-IMAGE-01 the box in a tile takes a pasted or dropped image', () => {
    const { client } = connect([project]);
    const html = renderToStaticMarkup(createElement(ClientContext, { value: client }, tile()));
    expect(html).toContain('aria-label="Nhắn LamThem"');
    expect(takesImages(html)).toBe(true);
  });
});
