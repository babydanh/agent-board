import './desktop.css';

import { useEffect, useRef, useSyncExternalStore } from 'react';

import { draftKey } from '../client.js';
import type { MessageBoxProps } from '../features.js';
import { useClient } from '../hooks.js';
import { savesOf, takeImages } from './images.js';

/** Images pasted or dropped: nothing to see until one comes. */
export default function MessageBox({ orchestra: { id }, jobId }: MessageBoxProps) {
  const saves = savesOf(useClient());
  const mark = useRef<HTMLSpanElement>(null);
  const { saving, error } = useSyncExternalStore(saves.subscribe, () =>
    saves.state(draftKey(id, jobId)),
  );
  useEffect(
    () => takeImages(mark.current!.closest('form')!, saves, { id, jobId }),
    [saves, id, jobId],
  );
  return (
    <span ref={mark} className={error ? 'imageNote err' : 'imageNote'} role="status">
      {saving ? 'Đang lưu ảnh…' : error}
    </span>
  );
}
