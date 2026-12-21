/**
 * useVoiceInput: the composer's microphone and screen capture.
 *
 * Recording uses MediaRecorder in the page; the audio goes to the board server, which asks
 * Groq for the text (see server/src/voice/voiceRoutes.ts). The browser's own speech API is not
 * used: Brave does not provide its recognition service. Capture waits a few seconds so the user
 * can bring the window to show to the front, then the server takes the whole screen.
 */

import { useEffect, useRef, useState } from 'react';

import { serverToken } from '../transport/serverToken.js';

export type VoiceState = 'idle' | 'recording' | 'transcribing';

const TRANSCRIBE_ROUTE = '/api/voice/transcribe';
const CAPTURE_ROUTE = '/api/voice/capture';
export const CAPTURE_DELAY_SECONDS = 3;

function authHeaders(): Record<string, string> {
  return serverToken === null ? {} : { Authorization: `Bearer ${serverToken}` };
}

async function errorOf(response: Response, fallback: string): Promise<string> {
  const body = (await response.json().catch(() => null)) as { error?: unknown } | null;
  return typeof body?.error === 'string' ? body.error : fallback;
}

const MIC_KEY = 'company.voice.mic.v1';

export interface VoiceMic {
  readonly id: string;
  readonly label: string;
}

export function useVoiceInput(
  onText: (text: string) => void,
  onError: (message: string) => void,
): {
  readonly state: VoiceState;
  readonly seconds: number;
  /** The microphone's loudness right now while recording, 0–1 scaled for display. */
  readonly level: number;
  readonly toggle: () => void;
  /** The microphones the browser lists; names appear once the page has been allowed to use one. */
  readonly mics: readonly VoiceMic[];
  /** The chosen microphone's id, or '' for the browser's default. */
  readonly micId: string;
  readonly chooseMic: (id: string) => void;
} {
  const [state, setState] = useState<VoiceState>('idle');
  const [seconds, setSeconds] = useState(0);
  const [liveLevel, setLiveLevel] = useState(0);
  const [mics, setMics] = useState<readonly VoiceMic[]>([]);
  const [micId, setMicId] = useState(() => window.localStorage.getItem(MIC_KEY) ?? '');
  const recorder = useRef<MediaRecorder | null>(null);
  /** Set from the press until recording starts: a second press meanwhile opens no second microphone. */
  const starting = useRef(false);
  const handlers = useRef({ onText, onError });
  handlers.current = { onText, onError };

  const listMics = async () => {
    const devices = (await navigator.mediaDevices?.enumerateDevices().catch(() => [])) ?? [];
    setMics(
      devices
        .filter(
          (device) =>
            device.kind === 'audioinput' &&
            device.deviceId !== 'default' &&
            device.deviceId !== 'communications',
        )
        .map((device, index) => ({
          id: device.deviceId,
          label: device.label || `Mic ${index + 1}`,
        })),
    );
  };
  useEffect(() => {
    void listMics();
    navigator.mediaDevices?.addEventListener('devicechange', listMics);
    return () => navigator.mediaDevices?.removeEventListener('devicechange', listMics);
  }, []);

  useEffect(() => {
    if (state !== 'recording') return undefined;
    const started = Date.now();
    const timer = window.setInterval(
      () => setSeconds(Math.floor((Date.now() - started) / 1000)),
      250,
    );
    return () => window.clearInterval(timer);
  }, [state]);
  // Leaving the page mid-recording releases the microphone.
  useEffect(() => () => recorder.current?.stream.getTracks().forEach((track) => track.stop()), []);

  async function start(): Promise<void> {
    if (starting.current || recorder.current !== null) return;
    starting.current = true;
    let stream: MediaStream | null = null;
    try {
      // A chosen mic that was unplugged falls back to the browser's default.
      stream = await navigator.mediaDevices.getUserMedia({
        audio: micId === '' ? true : { deviceId: { ideal: micId } },
      });
      void listMics();
      const opened = stream;
      const chunks: Blob[] = [];
      const next = new MediaRecorder(opened);
      const level = listenLevel(opened, setLiveLevel);
      next.addEventListener('dataavailable', (event) => chunks.push(event.data));
      next.addEventListener('stop', () => {
        const loudest = level.stop();
        opened.getTracks().forEach((track) => track.stop());
        recorder.current = null;
        // Whisper invents a sentence over silence: a recording nobody spoke into is not sent.
        if (loudest < SPEECH_LEVEL) {
          setState('idle');
          handlers.current.onError('Không nghe thấy tiếng nói: kiểm tra mic rồi nói lại.');
          return;
        }
        void transcribe(new Blob(chunks, { type: next.mimeType || 'audio/webm' }));
      });
      next.start();
      recorder.current = next;
      setSeconds(0);
      setState('recording');
    } catch {
      stream?.getTracks().forEach((track) => track.stop());
      handlers.current.onError('Không mở được mic: cho phép trình duyệt dùng micro rồi thử lại.');
    } finally {
      starting.current = false;
    }
  }

  async function transcribe(audio: Blob): Promise<void> {
    if (audio.size === 0) {
      setState('idle');
      return;
    }
    setState('transcribing');
    try {
      const response = await fetch(TRANSCRIBE_ROUTE, {
        method: 'POST',
        headers: { ...authHeaders(), 'Content-Type': audio.type.split(';')[0] || 'audio/webm' },
        body: audio,
      });
      if (!response.ok) throw new Error(await errorOf(response, 'Không chép được giọng nói.'));
      const body = (await response.json()) as { text?: unknown };
      const text = typeof body.text === 'string' ? body.text.trim() : '';
      if (text !== '') handlers.current.onText(text);
      else
        handlers.current.onError(
          'Không nghe ra chữ nào: bấm ▾ cạnh 🎤 xem đúng mic chưa, nói gần mic rồi thử lại.',
        );
    } catch (error) {
      handlers.current.onError(
        error instanceof Error ? error.message : 'Không chép được giọng nói.',
      );
    } finally {
      setState('idle');
    }
  }

  return {
    state,
    seconds,
    level: state === 'recording' ? liveLevel : 0,
    mics,
    micId,
    chooseMic: (id) => {
      setMicId(id);
      try {
        window.localStorage.setItem(MIC_KEY, id);
      } catch {
        // Storage is optional in embedded and restricted browser contexts.
      }
    },
    toggle: () => {
      if (state === 'recording') recorder.current?.stop();
      else if (state === 'idle') void start();
    },
  };
}

/** The whole screen as a PNG file, taken by the board server. */
export async function captureScreen(): Promise<File> {
  const response = await fetch(CAPTURE_ROUTE, { method: 'POST', headers: authHeaders() });
  if (!response.ok) throw new Error(await errorOf(response, 'Không chụp được màn hình.'));
  return new File([await response.blob()], `man-hinh-${Date.now()}.png`, { type: 'image/png' });
}

/** RMS level (0–1) that counts as someone speaking; room noise stays well below it. Not tuned on a real mic yet. */
const SPEECH_LEVEL = 0.02;

/**
 * Follows the microphone's loudness while recording; `stop` returns the loudest RMS heard, or
 * Infinity when the audio graph never ran (a suspended context measures nothing, which is not silence).
 */
function listenLevel(
  stream: MediaStream,
  onLevel: (level: number) => void,
): { stop: () => number } {
  const context = new AudioContext();
  void context.resume();
  const analyser = context.createAnalyser();
  analyser.fftSize = 2048;
  context.createMediaStreamSource(stream).connect(analyser);
  const samples = new Float32Array(analyser.fftSize);
  let loudest = 0;
  let measured = false;
  const timer = window.setInterval(() => {
    if (context.state !== 'running') return;
    measured = true;
    analyser.getFloatTimeDomainData(samples);
    let sum = 0;
    for (const sample of samples) sum += sample * sample;
    const rms = Math.sqrt(sum / samples.length);
    loudest = Math.max(loudest, rms);
    // Speech sits around 0.02–0.2 RMS: ×5 makes a normal voice fill most of the meter.
    onLevel(Math.min(1, rms * 5));
  }, 100);
  return {
    stop: () => {
      window.clearInterval(timer);
      void context.close();
      return measured ? loudest : Number.POSITIVE_INFINITY;
    },
  };
}
