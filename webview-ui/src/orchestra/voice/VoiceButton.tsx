import './voice.css';

import { useEffect, useRef } from 'react';

import { draftKey } from '../client.js';
import type { MessageBoxProps } from '../features.js';
import { useOrchestra } from '../hooks.js';
import { MicView } from './MicView.js';
import { useMic } from './useMic.js';
import { appended } from './write.js';

function Mic({ orchestra, jobId, text, setText }: MessageBoxProps) {
  /** A message on its way empties the box when it arrives: words written meanwhile wait. */
  const busy = useOrchestra((s) => !!s.drafts[draftKey(orchestra.id, jobId)]?.busy);
  const waiting = useRef('');
  // `useMic` calls the newest of these: the words arrive later, when the text may have changed.
  const mic = useMic((words) => {
    if (busy) waiting.current = appended(waiting.current, words);
    else setText(appended(text, words));
  });
  useEffect(() => {
    if (busy || !waiting.current) return;
    setText(appended(text, waiting.current));
    waiting.current = '';
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only the end of the sending matters
  }, [busy]);

  // A box that is hidden shows no recording: it ends there.
  const here = useRef<HTMLSpanElement>(null);
  const { state, halt } = mic;
  useEffect(() => {
    if (state !== 'recording' || !here.current) return;
    const seen = new IntersectionObserver(([box]) => !box.isIntersecting && halt());
    seen.observe(here.current);
    return () => seen.disconnect();
  }, [state, halt]);

  return (
    <span className="voiceBox" ref={here}>
      <MicView
        state={mic.state}
        note={mic.note}
        onPress={mic.press}
        onAgree={mic.agree}
        onCancel={mic.cancel}
      />
    </span>
  );
}

/**
 * The microphone of the message box: the words are added to the text, not sent. One per box:
 * what was said for one conductor never lands in another's.
 */
export default function VoiceButton(props: MessageBoxProps) {
  return <Mic key={draftKey(props.orchestra.id, props.jobId)} {...props} />;
}
