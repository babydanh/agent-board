import './desktop.css';

import { useEffect, useRef, useState } from 'react';

import type { MessageBoxProps } from '../features.js';
import { useClient } from '../hooks.js';
import { takeImages } from './images.js';

/** Images pasted or dropped: nothing to see until one comes. */
export default function MessageBox({ orchestra, jobId }: MessageBoxProps) {
  const client = useClient();
  const mark = useRef<HTMLSpanElement>(null);
  const receiver = useRef({ id: orchestra.id, jobId });
  const [state, setState] = useState({ saving: false, error: '' });
  useEffect(() => {
    receiver.current = { id: orchestra.id, jobId };
  }, [orchestra.id, jobId]);
  useEffect(
    () => takeImages(mark.current!.closest('form')!, client, () => receiver.current, setState),
    [client],
  );
  return (
    <span ref={mark} className={state.error ? 'imageNote err' : 'imageNote'} role="status">
      {state.saving ? 'Đang lưu ảnh…' : state.error}
    </span>
  );
}
