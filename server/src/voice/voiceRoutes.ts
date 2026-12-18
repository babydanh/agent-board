/**
 * Voice routes: what the composer's 🎤 and 📸 buttons call.
 *
 * POST /api/voice/transcribe takes the recorded audio and returns its text from Groq's
 * whisper-large-v3-turbo (Vietnamese). POST /api/voice/capture returns a PNG of the whole
 * screen taken by cua-driver. Both need the board's bearer token: a page on another origin
 * cannot read it, and the Authorization header makes its request preflight, which the board
 * never approves. The screen PNG lives in a temp file only until it is read.
 */

import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

import type { FastifyInstance } from 'fastify';

import { bearerTokenValid } from '../wsAuth.js';

const execFileAsync = promisify(execFile);

export const VOICE_TRANSCRIBE_ROUTE = '/api/voice/transcribe';
export const VOICE_CAPTURE_ROUTE = '/api/voice/capture';

const GROQ_TRANSCRIBE_URL = 'https://api.groq.com/openai/v1/audio/transcriptions';
const GROQ_MODEL = 'whisper-large-v3-turbo';
const GROQ_KEY_NAME = 'GROQ_API_KEY';
/** Groq's free tier takes files up to 25 MB; a spoken prompt is far below it. */
const MAX_AUDIO_BYTES = 25 * 1024 * 1024;
const TRANSCRIBE_TIMEOUT_MS = 60_000;
const CAPTURE_TIMEOUT_MS = 20_000;
/** Long edge of the screen PNG: enough to read UI text, small enough to attach. */
const CAPTURE_MAX_DIMENSION = 1920;

export const VOICE_NO_KEY_REASON =
  'Chưa có GROQ_API_KEY: tạo key ở console.groq.com/keys, đặt biến môi trường User GROQ_API_KEY rồi bấm mic lại.';

/**
 * What the voice routes run: Node's own (`createNodeVoice`) or, when the Rust host serves voice,
 * its stub (`rustVoice`, design §5.8.6), which keeps the Groq key in Rust.
 */
export interface VoiceService {
  /** What was said, or undefined when no Groq key is set; rejects with a reason the user reads. */
  transcribe(audio: Buffer, contentType: string): Promise<string | undefined>;
  captureScreen(): Promise<Buffer>;
}

export interface VoiceRoutesOptions {
  readonly token: string;
  /** Replaces the three functions below. */
  readonly voice?: VoiceService;
  /** The Groq key; the default reads the process env, then the Windows User env set after the board started. */
  readonly groqKey?: () => Promise<string | undefined>;
  readonly transcribe?: (audio: Buffer, contentType: string, key: string) => Promise<string>;
  readonly captureScreen?: () => Promise<Buffer>;
}

/** Node's voice service; each function left out takes its default. */
export function createNodeVoice(
  options: Pick<VoiceRoutesOptions, 'groqKey' | 'transcribe' | 'captureScreen'> = {},
): VoiceService {
  const groqKey = options.groqKey ?? readGroqKey;
  const transcribe = options.transcribe ?? transcribeWithGroq;
  return {
    transcribe: async (audio, contentType) => {
      const key = await groqKey();
      return key === undefined ? undefined : transcribe(audio, contentType, key);
    },
    captureScreen: options.captureScreen ?? captureWithCuaDriver,
  };
}

export function registerVoiceRoutes(app: FastifyInstance, options: VoiceRoutesOptions): void {
  const voice = options.voice ?? createNodeVoice(options);

  // Raw audio bodies are parsed only inside this scope.
  void app.register(async (scope) => {
    scope.addContentTypeParser(
      /^audio\//,
      { parseAs: 'buffer', bodyLimit: MAX_AUDIO_BYTES },
      (_request, body, done) => done(null, body),
    );

    scope.post(VOICE_TRANSCRIBE_ROUTE, async (request, reply) => {
      if (!bearerTokenValid(request.headers.authorization, options.token))
        return reply.code(401).send({ error: 'unauthorized' });
      const audio = request.body;
      if (!Buffer.isBuffer(audio) || audio.length === 0)
        return reply.code(400).send({ error: 'Không nhận được âm thanh.' });
      let text: string | undefined;
      try {
        text = await voice.transcribe(audio, request.headers['content-type'] ?? 'audio/webm');
      } catch (error) {
        const reason = error instanceof Error ? error.message : 'Không chép được giọng nói.';
        request.log.warn({ audioBytes: audio.length, reason }, 'voice transcribe failed');
        return reply.code(502).send({ error: reason });
      }
      if (text === undefined) return reply.code(503).send({ error: VOICE_NO_KEY_REASON });
      // Only sizes are logged: the words are the user's.
      request.log.info({ audioBytes: audio.length, textChars: text.length }, 'voice transcribed');
      return reply.send({ text });
    });

    scope.post(VOICE_CAPTURE_ROUTE, async (request, reply) => {
      if (!bearerTokenValid(request.headers.authorization, options.token))
        return reply.code(401).send({ error: 'unauthorized' });
      let png: Buffer;
      try {
        png = await voice.captureScreen();
      } catch (error) {
        return reply
          .code(502)
          .send({ error: error instanceof Error ? error.message : 'Không chụp được màn hình.' });
      }
      return reply.type('image/png').send(png);
    });
  });
}

/** A Groq key looks like `gsk_…`; a placeholder such as `<key>` counts as no key. */
const GROQ_KEY_SHAPE = /^gsk_[A-Za-z0-9]+$/;

/**
 * The process env first; on Windows a key set as a User variable after the board started is read
 * from the registry on every call (one quick `reg query`), so a corrected key works without a restart.
 */
async function readGroqKey(): Promise<string | undefined> {
  const fromEnv = process.env[GROQ_KEY_NAME]?.trim();
  if (fromEnv !== undefined && GROQ_KEY_SHAPE.test(fromEnv)) return fromEnv;
  if (process.platform !== 'win32') return undefined;
  const output = await run('reg', ['query', 'HKCU\\Environment', '/v', GROQ_KEY_NAME], 5_000).catch(
    () => '',
  );
  const value = new RegExp(`${GROQ_KEY_NAME}\\s+REG_\\w+\\s+(\\S+)`).exec(output)?.[1];
  return value !== undefined && GROQ_KEY_SHAPE.test(value) ? value : undefined;
}

/** `url` is Groq's endpoint; tests point it at a fake on loopback. */
export async function transcribeWithGroq(
  audio: Buffer,
  contentType: string,
  key: string,
  url = GROQ_TRANSCRIBE_URL,
): Promise<string> {
  const form = new FormData();
  const extension = contentType.includes('ogg')
    ? 'ogg'
    : contentType.includes('mp4')
      ? 'mp4'
      : contentType.includes('wav')
        ? 'wav'
        : 'webm';
  form.append(
    'file',
    new Blob([new Uint8Array(audio)], { type: contentType }),
    `prompt.${extension}`,
  );
  form.append('model', GROQ_MODEL);
  form.append('language', 'vi');
  // Segments carry no_speech_prob: Whisper writes a stock phrase ("Hãy subscribe cho kênh…") over silence.
  form.append('response_format', 'verbose_json');
  form.append('temperature', '0');
  // Whisper writes English dev words said in a Vietnamese sentence by sound ("commit" → "cầm mít");
  // a prompt naming them steers it to the spelling a developer means.
  form.append('prompt', WHISPER_VOCABULARY);
  const response = await fetch(url, {
    method: 'POST',
    headers: { Authorization: `Bearer ${key}` },
    body: form,
    signal: AbortSignal.timeout(TRANSCRIBE_TIMEOUT_MS),
  });
  if (!response.ok) {
    // Groq's error body names the problem (bad key, rate limit); it never echoes the key.
    const detail = (await response.text()).slice(0, 300);
    throw new Error(`Groq trả lỗi ${response.status}: ${detail}`);
  }
  return spokenText(await response.json());
}

export const WHISPER_VOCABULARY =
  'Lập trình: commit, push, merge, rebase, branch, worktree, pull request, deploy, staging, production, repo, Board, agent, omp, Claude, API, backend, frontend, component, test, build, bug, fix, refactor.';

/** Above this, Whisper itself judges a segment to hold no speech. */
const NO_SPEECH_LIMIT = 0.5;
/**
 * Whole sentences Whisper writes over silence in Vietnamese (YouTube outros it was trained on);
 * Groq still reports no_speech_prob 0 for them. Only a transcript that is nothing but one of them
 * is dropped: the same words inside a real prompt ("thêm nút đăng ký kênh") stay.
 */
const SILENCE_OUTROS: readonly RegExp[] = [
  /^(hãy )?(subscribe|đăng ký) cho kênh\b.{0,60}$/iu,
  /^.{0,20}(để )?(không|đừng) bỏ lỡ những video.{0,30}$/iu,
  /^cảm ơn các bạn đã (theo dõi|xem|lắng nghe).{0,30}$/iu,
  /^(subtitles by|phụ đề bởi).{0,40}$/iu,
  // Over silence Whisper echoes the start of the vocabulary prompt (measured: " Lập trình"); only that exact echo.
  /^lập trình[\s:.]*$/iu,
];

/**
 * What was said. When every segment is judged speechless, or the whole transcript is a known
 * outro, nothing was said; otherwise the text stays whole, so a pause mid-sentence loses nothing.
 */
export function spokenText(body: unknown): string {
  const record =
    typeof body === 'object' && body !== null
      ? (body as { text?: unknown; segments?: unknown })
      : {};
  const segments = Array.isArray(record.segments)
    ? (record.segments as { text?: unknown; no_speech_prob?: unknown }[])
    : [];
  const texts = segments.flatMap((segment) =>
    typeof segment?.text === 'string' ? [segment.text.trim()] : [],
  );
  const text = (
    texts.length > 0 ? texts.join(' ') : typeof record.text === 'string' ? record.text : ''
  )
    .replace(/\s+/g, ' ')
    .trim();
  const speechless =
    segments.length > 0 &&
    segments.every(
      (segment) =>
        typeof segment?.no_speech_prob === 'number' && segment.no_speech_prob > NO_SPEECH_LIMIT,
    );
  return speechless || SILENCE_OUTROS.some((outro) => outro.test(text)) ? '' : text;
}

async function captureWithCuaDriver(): Promise<Buffer> {
  const file = join(tmpdir(), `board-capture-${randomUUID()}.png`);
  const args = JSON.stringify({
    max_image_dimension: CAPTURE_MAX_DIMENSION,
    screenshot_out_file: file,
  });
  try {
    await run('cua-driver', ['call', 'get_desktop_state', args], CAPTURE_TIMEOUT_MS);
    return await readFile(file);
  } finally {
    await rm(file, { force: true });
  }
}

async function run(file: string, args: readonly string[], timeoutMs: number): Promise<string> {
  const { stdout } = await execFileAsync(file, [...args], {
    encoding: 'utf8',
    timeout: timeoutMs,
    windowsHide: true,
    maxBuffer: 1024 * 1024,
  });
  return stdout;
}
