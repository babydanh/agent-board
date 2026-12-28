/** Rich: what an agent said, coloured by what each part of it is. */

import { memo } from 'react';

import { type RichLine, richLines, type RichPart } from './richLines.js';

export function Parts({ parts }: { parts: readonly RichPart[] }) {
  return parts.map(({ tone, text }, at) =>
    tone === undefined ? (
      text
    ) : (
      <span key={at} data-part={tone}>
        {text}
      </span>
    ),
  );
}

function Row({ line }: { line: RichLine }) {
  const { kind, indent, mark, parts } = line;
  return (
    <div
      data-rich={kind}
      style={indent > 0 ? { marginLeft: `${Math.min(indent, 8)}ch` } : undefined}
    >
      {mark !== undefined && <b data-mark={kind}>{mark}</b>}
      <span>
        <Parts parts={parts} />
      </span>
    </div>
  );
}

export const Rich = memo(function Rich({ text }: { text: string }) {
  return richLines(text).map((line, at) => <Row key={at} line={line} />);
});
