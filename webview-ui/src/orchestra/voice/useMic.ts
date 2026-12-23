import { useCallback, useEffect, useRef, useState } from 'react';

import { useClient } from '../hooks.js';
import type { MicState } from './MicView.js';
import { writeDown } from './write.js';

const AGREED = 'orchestra.voice.agreed';
/** A recording that is forgotten ends by itself. */
const LONGEST_MS = 3 * 60_000;
const NO_MIC = 'Không mở được mic, cho phép dùng micro rồi thử lại';
const NOTHING = 'Không nghe ra chữ nào, thử nói lại';

const agreed = () => {
  try {
    return localStorage.getItem(AGREED) === '1';
  } catch {
    return false;
  }
};

/** Opens the microphone and records until the returned recorder is stopped. */
async function record(onSound: (sound: Blob) => void): Promise<MediaRecorder> {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const release = () => stream.getTracks().forEach((track) => track.stop());
  try {
    const recorder = new MediaRecorder(stream);
    const parts: Blob[] = [];
    const timer = setTimeout(() => recorder.state !== 'inactive' && recorder.stop(), LONGEST_MS);
    recorder.ondataavailable = (event) => parts.push(event.data);
    recorder.onstop = () => {
      clearTimeout(timer);
      release();
      onSound(new Blob(parts, { type: recorder.mimeType || 'audio/webm' }));
    };
    recorder.start();
    return recorder;
  } catch (error) {
    release();
    throw error;
  }
}

/** The life of one recording: asked, agreed, recorded, written down. */
export function useMic(onWords: (words: string) => void) {
  const client = useClient();
  const [state, setState] = useState<MicState>('idle');
  const [note, setNote] = useState('');
  const recorder = useRef<MediaRecorder | null>(null);
  /** A second press while the first is still under way opens nothing. */
  const busy = useRef(false);
  const gone = useRef(false);
  const opening = useRef(false);
  const hear = useRef(onWords);
  useEffect(() => {
    hear.current = onWords;
  });

  const stop = (message = '') => {
    busy.current = false;
    setNote(message);
    setState('idle');
  };
  const send = async (sound: Blob) => {
    recorder.current = null;
    if (gone.current) return;
    setState('writing');
    const result = await writeDown(client, sound);
    if (gone.current) return;
    if (result.ok && result.data.text) hear.current(result.data.text);
    stop(result.ok ? (result.data.text ? '' : NOTHING) : result.message);
  };
  const start = async () => {
    try {
      const next = await record((sound) => void send(sound));
      if (gone.current) return next.stop();
      recorder.current = next;
      setState('recording');
    } catch {
      stop(NO_MIC);
    }
  };
  const press = async () => {
    if (recorder.current) return recorder.current.stop();
    if (busy.current) return;
    busy.current = true;
    setNote('');
    const result = await client.request('voice.state', {});
    if (!result.ok) return stop(result.message);
    if (!result.data.ready) return stop(result.data.note);
    if (!agreed()) return setState('consent');
    await start();
  };

  // Leaving releases the microphone; what was said is dropped.
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      recorder.current?.stop();
    };
  }, []);

  return {
    state,
    note,
    /** Ends a recording that is running; what was said is still written down. */
    halt: useCallback(() => recorder.current?.stop(), []),
    press: () => void press(),
    agree: () => {
      // The button is pressed twice before the box is gone.
      if (opening.current) return;
      opening.current = true;
      // The box goes at once: nothing in it may still be pressed while the browser asks.
      setState('writing');
      try {
        localStorage.setItem(AGREED, '1');
      } catch {
        // Storage is off: asked again next time.
      }
      void start().finally(() => (opening.current = false));
    },
    cancel: () => stop(),
  };
}
