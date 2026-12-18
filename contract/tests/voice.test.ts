/**
 * TC-CONTRACT-VOICE-01..03: the voice routes with fake cua-driver and reg
 * (server/src/voice/voiceRoutes.ts). The Groq call itself is never made: the
 * fake registry holds no key and the launcher strips GROQ_API_KEY.
 */
import * as fs from 'node:fs';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, describe, expect, it } from 'vitest';

import { httpRequest } from '../src/client.js';
import { PNG_1X1 } from '../src/fakes.js';
import { type Board, launch } from '../src/launch.js';
import { normalize } from '../src/normalize.js';

const GOLDEN = fileURLToPath(new URL('../golden/voice/routes.jsonl', import.meta.url));
interface VoiceRequest {
  route: '/api/voice/transcribe' | '/api/voice/capture';
  /** Raw body bytes, as UTF-8 text. */
  body?: string;
  contentType?: string;
}

/** Fixed exchanges; each is POSTed with the valid Bearer token. */
const REQUESTS: VoiceRequest[] = [
  { route: '/api/voice/transcribe', body: '', contentType: 'audio/webm' },
  { route: '/api/voice/transcribe', body: 'fake-audio-bytes', contentType: 'audio/webm' },
  { route: '/api/voice/capture' },
];

interface VoiceLine {
  request: VoiceRequest;
  response: { status: number; contentType: string; body: unknown };
}

let board: Board;
beforeAll(async () => {
  board = await launch({ fakes: ['cua-driver', 'reg'] });
});
afterAll(async () => {
  await board?.stop();
});

async function exchange(request: VoiceRequest): Promise<VoiceLine['response']> {
  const response = await httpRequest(board, 'POST', request.route, {
    authorization: `Bearer ${board.token}`,
    headers: request.contentType ? { 'content-type': request.contentType } : {},
    ...(request.body === undefined ? {} : { body: new TextEncoder().encode(request.body) }),
  });
  const body =
    response.json ??
    (response.contentType.startsWith('image/')
      ? { base64: Buffer.from(response.bytes).toString('base64') }
      : response.text);
  return {
    status: response.status,
    contentType: response.contentType,
    body: normalize(body, board),
  };
}

async function replay(): Promise<VoiceLine[]> {
  const lines: VoiceLine[] = [];
  for (const request of REQUESTS) lines.push({ request, response: await exchange(request) });
  return lines;
}

describe('TC-CONTRACT-VOICE-01..03 voice routes against fakes', () => {
  it('replies match the golden recorded from the Node board', async () => {
    const actual = await replay();
    if (process.env.CONTRACT_RECORD === '1') {
      fs.mkdirSync(path.dirname(GOLDEN), { recursive: true });
      fs.writeFileSync(GOLDEN, actual.map((line) => JSON.stringify(line)).join('\n') + '\n');
    }
    const golden = fs
      .readFileSync(GOLDEN, 'utf-8')
      .split('\n')
      .filter((line) => line.trim() !== '')
      .map((line) => JSON.parse(line) as VoiceLine);
    expect(actual).toEqual(golden);
  });

  it('the golden pins the no-key refusal, the empty-audio refusal and the fake PNG', () => {
    const golden = fs
      .readFileSync(GOLDEN, 'utf-8')
      .trim()
      .split('\n')
      .map((line) => JSON.parse(line) as VoiceLine);
    expect(golden.map((line) => line.response.status)).toEqual([400, 503, 200]);
    expect(golden[1].response.body).toEqual({
      error:
        'Chưa có GROQ_API_KEY: tạo key ở console.groq.com/keys, đặt biến môi trường User GROQ_API_KEY rồi bấm mic lại.',
    });
    expect(golden[2].response.body).toEqual({ base64: PNG_1X1.toString('base64') });
  });

  it('capture ran the fake cua-driver; only Windows asks the registry', () => {
    const [capture] = board.fakes!.calls('cua-driver');
    expect(capture.args.slice(0, 2)).toEqual(['call', 'get_desktop_state']);
    expect(JSON.parse(capture.args[2])).toMatchObject({ max_image_dimension: 1920 });
    expect(board.fakes!.calls('reg')).toHaveLength(process.platform === 'win32' ? 1 : 0);
  });
});
