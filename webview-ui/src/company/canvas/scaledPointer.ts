/**
 * scaledPointer: a terminal counts its cells in the pixels it was laid out in, while the canvas
 * draws it larger or smaller. The mouse is reported to it as if it were drawn at full size, so what
 * is marked is what the pointer is on.
 */

interface Point {
  x: number;
  y: number;
}

const TYPES = ['mousedown', 'mousemove', 'mouseup'] as const;

export function unscaled(at: Point, corner: { left: number; top: number }, scale: number): Point {
  return {
    x: corner.left + (at.x - corner.left) / scale,
    y: corner.top + (at.y - corner.top) / scale,
  };
}

/** Until the returned function is called. Marking goes on outside the box, as it does in xterm. */
export function reportUnscaled(box: HTMLElement): () => void {
  const over = new AbortController();
  let marking = false;
  const report = (event: MouseEvent) => {
    const target = event.target as Element;
    // The copies made below come by here too.
    if (!event.isTrusted || !(marking || box.contains(target))) return;
    marking = event.type === 'mousedown' || (marking && event.type === 'mousemove');
    const screen = box.querySelector<HTMLElement>('.xterm-screen');
    if (!screen || screen.offsetWidth === 0) return;
    const rect = screen.getBoundingClientRect();
    const scale = rect.width / screen.offsetWidth;
    if (Math.abs(scale - 1) < 0.005) return;
    event.stopImmediatePropagation();
    const { x, y } = unscaled({ x: event.clientX, y: event.clientY }, rect, scale);
    const { button, buttons, detail, shiftKey, altKey, ctrlKey, metaKey } = event;
    const keys = { button, buttons, detail, shiftKey, altKey, ctrlKey, metaKey };
    const place = { clientX: x, clientY: y, view: window };
    const copy = new MouseEvent(event.type, {
      ...keys,
      ...place,
      bubbles: true,
      cancelable: true,
      composed: true,
    });
    if (!target.dispatchEvent(copy)) event.preventDefault();
  };
  for (const type of TYPES)
    window.addEventListener(type, report, { capture: true, signal: over.signal });
  return () => over.abort();
}
