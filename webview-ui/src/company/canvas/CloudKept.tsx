/** What parts that are over still hold on their machines: shown with why, nothing to tick. */

import type { CSSProperties } from 'react';

import type { OrchestraCloudKept } from '../../../../core/src/orchestra.js';
import { sessionFaceHue } from '../projects/projectTreeView.js';
import { SessionFace } from '../projects/SessionFace.js';
import { sizeText } from './tidyList.js';

export function CloudKept({ items }: { items: readonly OrchestraCloudKept[] }) {
  if (items.length === 0) return null;
  return (
    <section>
      <h3>Trên cloud</h3>
      <ul className="cv-left">
        {items.map((item) => (
          <li key={`${item.machine}/${item.slug}`} data-kept="true">
            <span
              className="cv-wall-face"
              style={{ '--face-hue': sessionFaceHue(item.slug) } as CSSProperties}
            >
              <SessionFace mood="idle" hue={sessionFaceHue(item.slug)} />
            </span>
            <span className="cv-left-title">
              <b>
                {item.machine} · {item.slug}
              </b>
              <small>{item.why}</small>
            </span>
            <span className="cv-left-size">{item.kb > 0 ? sizeText(item.kb * 1024) : ''}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
