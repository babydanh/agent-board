/**
 * Conformance suite of the voice service (design §5.8.6; task 2.8a): one set of cases run
 * against every implementation of what the voice routes call. Each implementation runs its real
 * programs against fake `reg` and `cua-driver` on a PATH that holds nothing else, and its real
 * Groq client against a fake Groq on loopback, so no real key, registry, screen or Groq is used.
 */
import * as fs from 'node:fs';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import * as os from 'node:os';
import * as path from 'node:path';
import { fileURLToPath } from 'node:url';

import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { type Fakes, installFakes, PNG_1X1 } from '../../../contract/src/fakes.js';
import { AgentStateStore } from '../../src/agentStateStore.js';
import { createHttpServer } from '../../src/httpServer.js';
import type { RustRpcClient } from '../../src/rust/rpcClient.js';
import { rustVoice, VOICE_SERVICE } from '../../src/rust/services.js';
import {
  createNodeVoice,
  transcribeWithGroq,
  VOICE_CAPTURE_ROUTE,
  VOICE_NO_KEY_REASON,
  VOICE_TRANSCRIBE_ROUTE,
  type VoiceService,
  WHISPER_VOCABULARY,
} from '../../src/voice/voiceRoutes.js';
import { BUILD_TIMEOUT_MS, hasRust, type RustServe, startServe, stopServe } from './rustServe.js';

// Passes through to Node's voice; the swap test checks it is never built.
vi.mock('../../src/voice/voiceRoutes.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../src/voice/voiceRoutes.js')>();
  return { ...actual, createNodeVoice: vi.fn(actual.createNodeVoice) };
});

const CONTRACT_FAKES = fileURLToPath(new URL('../../../contract/fakes/bin', import.meta.url));
const GROQ_PATH = '/openai/v1/audio/transcriptions';
const ENV_KEY = 'gsk_conformanceEnv1';
const REGISTRY_KEY = 'gsk_conformanceRegistry1';
const REG_ARGS = ['query', 'HKCU\\Environment', '/v', 'GROQ_API_KEY'];

/** Fake reg.exe: answers what reg.json says, else "no such value" like the contract fake. */
const FAKE_REG = `'use strict';
const { start } = require('./_common.cjs');
const { config } = start('reg');
if (config.stdout) {
  process.stdout.write(config.stdout);
  process.exit(0);
}
process.stderr.write('ERROR: The system was unable to find the specified registry key or value.\\n');
process.exit(1);
`;

/** What the fake Groq received. */
interface GroqRequest {
  method: string;
  url: string;
  authorization: string | undefined;
  form: FormData;
}

/** A loopback stand-in for Groq's transcription endpoint. */
interface FakeGroq {
  url: string;
  requests: GroqRequest[];
  reply(status: number, body: string): void;
  close(): Promise<void>;
}

async function startFakeGroq(): Promise<FakeGroq> {
  const requests: GroqRequest[] = [];
  let next = { status: 200, body: '{}' };
  const server: Server = createServer((request, response) => {
    const chunks: Buffer[] = [];
    request.on('data', (chunk: Buffer) => chunks.push(chunk));
    request.on('end', () => {
      const body = Buffer.concat(chunks);
      const parsed = new Request('http://fake.invalid', {
        method: 'POST',
        headers: { 'content-type': request.headers['content-type'] ?? '' },
        body,
      });
      void parsed.formData().then((form) => {
        requests.push({
          method: request.method ?? '',
          url: request.url ?? '',
          authorization: request.headers.authorization,
          form,
        });
        response.writeHead(next.status, { 'content-type': 'application/json' });
        response.end(next.body);
      });
    });
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  return {
    url: `http://127.0.0.1:${port}${GROQ_PATH}`,
    requests,
    reply: (status, body) => {
      next = { status, body };
    },
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

/** The fake programs and the environment that makes them the only ones found. */
interface VoiceFakes {
  root: string;
  fakes: Fakes;
  groq: FakeGroq;
  /** Variables to lay over the environment of whatever runs the voice service. */
  env: Record<string, string>;
  /** Hides one fake program until the returned function puts it back. */
  hide(name: string): () => void;
}

function pathKey(env: NodeJS.ProcessEnv): string {
  return Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
}

async function installVoiceFakes(): Promise<VoiceFakes> {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pa-conformance-voice-'));
  const fakes = installFakes(root, ['reg', 'cua-driver']);
  const scripts = path.join(root, 'scripts');
  fs.mkdirSync(scripts);
  for (const name of ['_common.cjs', 'cua-driver.cjs'])
    fs.copyFileSync(path.join(CONTRACT_FAKES, name), path.join(scripts, name));
  fs.writeFileSync(path.join(scripts, 'reg.cjs'), FAKE_REG);
  const entry = (name: string) =>
    path.join(fakes.bin, process.platform === 'win32' ? `${name}.exe` : name);
  const env: Record<string, string> = {
    // Only the fakes are on PATH: a missing fake can never fall through to a real program.
    [pathKey(process.env)]: fakes.bin,
    CONTRACT_FAKES_DIR: scripts,
    CONTRACT_FAKES_NODE: process.execPath,
    CONTRACT_FAKES_STATE: fakes.state,
    // Rust runs the system reg.exe by absolute path; this points it at the fake.
    PIXEL_AGENTS_REG_EXE: entry('reg'),
  };
  return {
    root,
    fakes,
    groq: await startFakeGroq(),
    env,
    hide: (name) => {
      fs.renameSync(entry(name), `${entry(name)}.off`);
      return () => fs.renameSync(`${entry(name)}.off`, entry(name));
    },
  };
}

/** One implementation under test; `groqKey` is GROQ_API_KEY in its environment (absent when undefined). */
interface VoiceImplementation {
  name: string;
  start(fakes: VoiceFakes, groqKey: string | undefined): Promise<VoiceService>;
  stop(): Promise<void>;
}

/** Node's own service, with the fakes' environment laid over process.env while it runs. */
function nodeImplementation(): VoiceImplementation {
  let saved: NodeJS.ProcessEnv | undefined;
  return {
    name: 'Node (voice/voiceRoutes.ts)',
    start: async (fakes, groqKey) => {
      saved = { ...process.env };
      delete process.env[pathKey(process.env)];
      Object.assign(process.env, fakes.env);
      if (groqKey === undefined) delete process.env.GROQ_API_KEY;
      else process.env.GROQ_API_KEY = groqKey;
      return createNodeVoice({
        transcribe: (audio, contentType, key) =>
          transcribeWithGroq(audio, contentType, key, fakes.groq.url),
      });
    },
    stop: async () => {
      if (!saved) return;
      for (const key of Object.keys(process.env)) if (!(key in saved)) delete process.env[key];
      Object.assign(process.env, saved);
    },
  };
}

const SPOKEN = {
  text: ' sửa nút đăng nhập',
  segments: [{ text: ' sửa nút đăng nhập', no_speech_prob: 0.01 }],
};
const AUDIO = Buffer.from('fake-audio-bytes');
/** The capture file Node names: `board-capture-<uuid>.png` in its temp dir. */
const CAPTURE_NAME =
  /^board-capture-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.png$/;

function voiceFilesLeft(): string[] {
  return fs.readdirSync(os.tmpdir()).filter((name) => name.startsWith('board-voice-'));
}

function voiceConformance(implementation: VoiceImplementation): void {
  describe(`voice conformance: ${implementation.name}`, () => {
    let fakes: VoiceFakes;

    beforeAll(async () => {
      fakes = await installVoiceFakes();
    });

    afterAll(async () => {
      await fakes.groq.close();
      fs.rmSync(fakes.root, { recursive: true, force: true });
    });

    beforeEach(() => {
      fakes.groq.requests.length = 0;
      fs.rmSync(path.join(fakes.fakes.state, 'calls.jsonl'), { force: true });
      fs.rmSync(path.join(fakes.fakes.state, 'cua-driver.json'), { force: true });
      fs.rmSync(path.join(fakes.fakes.state, 'reg.json'), { force: true });
    });

    describe('with GROQ_API_KEY set', () => {
      let voice: VoiceService;
      beforeAll(async () => {
        voice = await implementation.start(fakes, ENV_KEY);
      }, 600_000);
      afterAll(() => implementation.stop());

      it('TC-CONF-VOICE-01 sends the audio to Groq with its form and the key, returns the spoken text', async () => {
        fakes.groq.reply(200, JSON.stringify(SPOKEN));
        await expect(voice.transcribe(AUDIO, 'audio/webm')).resolves.toBe('sửa nút đăng nhập');
        expect(fakes.groq.requests).toHaveLength(1);
        const [request] = fakes.groq.requests;
        expect([request.method, request.url, request.authorization]).toEqual([
          'POST',
          GROQ_PATH,
          `Bearer ${ENV_KEY}`,
        ]);
        const file = request.form.get('file') as File;
        expect([file.name, file.type, Buffer.from(await file.arrayBuffer())]).toEqual([
          'prompt.webm',
          'audio/webm',
          AUDIO,
        ]);
        expect(
          ['model', 'language', 'response_format', 'temperature', 'prompt'].map((name) =>
            request.form.get(name),
          ),
        ).toEqual(['whisper-large-v3-turbo', 'vi', 'verbose_json', '0', WHISPER_VOCABULARY]);
        expect(fakes.fakes.calls('reg')).toEqual([]);
        expect(voiceFilesLeft()).toEqual([]);
      });

      it('TC-CONF-VOICE-02 names the file after the content type', async () => {
        fakes.groq.reply(200, JSON.stringify(SPOKEN));
        for (const type of ['audio/ogg;codecs=opus', 'audio/mp4', 'audio/wav', 'audio/x-other'])
          await voice.transcribe(AUDIO, type);
        const files = fakes.groq.requests.map((request) => request.form.get('file') as File);
        expect(files.map((file) => [file.name, file.type])).toEqual([
          ['prompt.ogg', 'audio/ogg;codecs=opus'],
          ['prompt.mp4', 'audio/mp4'],
          ['prompt.wav', 'audio/wav'],
          ['prompt.webm', 'audio/x-other'],
        ]);
      });

      it('TC-CONF-VOICE-03 returns nothing for what Whisper writes over silence', async () => {
        fakes.groq.reply(
          200,
          JSON.stringify({ segments: [{ text: ' Hãy subscribe cho kênh', no_speech_prob: 0 }] }),
        );
        await expect(voice.transcribe(AUDIO, 'audio/webm')).resolves.toBe('');
      });

      it('TC-CONF-VOICE-04 rejects with Groq status and the first 300 characters of its error', async () => {
        const detail = `{"error":{"message":"Invalid API Key ${'x'.repeat(400)}"}}`;
        fakes.groq.reply(401, detail);
        const error = await voice.transcribe(AUDIO, 'audio/webm').catch((e: unknown) => e);
        expect(error).toBeInstanceOf(Error);
        expect((error as Error).message).toBe(`Groq trả lỗi 401: ${detail.slice(0, 300)}`);
        expect(voiceFilesLeft()).toEqual([]);
      });

      it('TC-CONF-VOICE-05 returns the PNG cua-driver wrote and leaves no file behind', async () => {
        await expect(voice.captureScreen()).resolves.toEqual(PNG_1X1);
        const [capture] = fakes.fakes.calls('cua-driver');
        expect(capture.args.slice(0, 2)).toEqual(['call', 'get_desktop_state']);
        const request = JSON.parse(capture.args[2]) as Record<string, unknown>;
        expect(Object.keys(request)).toEqual(['max_image_dimension', 'screenshot_out_file']);
        expect(request.max_image_dimension).toBe(1920);
        const out = request.screenshot_out_file as string;
        expect(path.dirname(out)).toBe(os.tmpdir());
        expect(path.basename(out)).toMatch(CAPTURE_NAME);
        expect(fs.existsSync(out)).toBe(false);
      });

      it('TC-CONF-VOICE-06 rejects with the command and its stderr when cua-driver fails', async () => {
        fakes.fakes.configure('cua-driver', { exitCode: 3, stderr: 'không có màn hình' });
        const error = await voice.captureScreen().catch((e: unknown) => e);
        const [capture] = fakes.fakes.calls('cua-driver');
        expect((error as Error).message).toBe(
          `Command failed: cua-driver ${capture.args.join(' ')}\nkhông có màn hình`,
        );
        const out = (JSON.parse(capture.args[2]) as { screenshot_out_file: string })
          .screenshot_out_file;
        expect(fs.existsSync(out)).toBe(false);
      });

      it('TC-CONF-VOICE-07 rejects with spawn ENOENT when cua-driver is not installed', async () => {
        const restore = fakes.hide('cua-driver');
        try {
          const error = await voice.captureScreen().catch((e: unknown) => e);
          expect((error as Error).message).toBe('spawn cua-driver ENOENT');
        } finally {
          restore();
        }
      });
    });

    describe('with only a placeholder in GROQ_API_KEY', () => {
      let voice: VoiceService;
      beforeAll(async () => {
        voice = await implementation.start(fakes, '<key>');
      }, 600_000);
      afterAll(() => implementation.stop());

      it('TC-CONF-VOICE-08 finds no key, never calls Groq, and asks the registry only on Windows', async () => {
        await expect(voice.transcribe(AUDIO, 'audio/webm')).resolves.toBeUndefined();
        expect(fakes.groq.requests).toEqual([]);
        expect(fakes.fakes.calls('reg')).toEqual(
          process.platform === 'win32' ? [{ args: REG_ARGS }] : [],
        );
      });

      it.runIf(process.platform === 'win32')(
        'TC-CONF-VOICE-09 uses the key set as a User variable in the registry',
        async () => {
          fakes.fakes.configure('reg', {
            stdout: `\r\nHKEY_CURRENT_USER\\Environment\r\n    GROQ_API_KEY    REG_SZ    ${REGISTRY_KEY}\r\n\r\n`,
          });
          fakes.groq.reply(200, JSON.stringify(SPOKEN));
          await expect(voice.transcribe(AUDIO, 'audio/webm')).resolves.toBe('sửa nút đăng nhập');
          expect(fakes.groq.requests.map((request) => request.authorization)).toEqual([
            `Bearer ${REGISTRY_KEY}`,
          ]);
        },
      );
    });
  });
}

/** The serve example's environment: the fakes, the fake Groq and `groqKey` as GROQ_API_KEY. */
function rustEnv(fakes: VoiceFakes, groqKey: string | undefined): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    ...fakes.env,
    PA_VOICE_GROQ_URL: fakes.groq.url,
  };
  delete env.GROQ_API_KEY;
  if (groqKey !== undefined) env.GROQ_API_KEY = groqKey;
  return env;
}

function rustImplementation(): VoiceImplementation {
  let rust: RustServe | undefined;
  return {
    name: 'stub + Rust (pa-services voice)',
    start: async (fakes, groqKey) => {
      rust = await startServe(rustEnv(fakes, groqKey), VOICE_SERVICE);
      return rustVoice(rust.client);
    },
    stop: async () => {
      await stopServe(rust);
      rust = undefined;
    },
  };
}

voiceConformance(nodeImplementation());
if (hasRust) voiceConformance(rustImplementation());

describe.runIf(hasRust)('swap: voice listed', () => {
  const TOKEN = 'conformance-token';
  let fakes: VoiceFakes;
  let rust: RustServe | undefined;

  beforeAll(async () => {
    fakes = await installVoiceFakes();
    rust = await startServe(rustEnv(fakes, undefined), VOICE_SERVICE);
  }, BUILD_TIMEOUT_MS);

  afterAll(async () => {
    await stopServe(rust);
    await fakes.groq.close();
    fs.rmSync(fakes.root, { recursive: true, force: true });
  });

  it('TC-CONF-VOICE-10 the board answers both routes through Rust and never builds the Node voice', async () => {
    const actual = await vi.importActual<typeof import('../../src/voice/voiceRoutes.js')>(
      '../../src/voice/voiceRoutes.js',
    );
    // Throws instead of running real programs if the swap ever regresses.
    vi.mocked(createNodeVoice)
      .mockClear()
      .mockImplementation(() => {
        throw new Error('the Node voice was built');
      });
    const { app } = await createHttpServer({
      embedded: true,
      token: TOKEN,
      store: new AgentStateStore(),
      voice: rustVoice((rust as RustServe).client),
    });
    try {
      const authorization = `Bearer ${TOKEN}`;
      const shot = await app.inject({
        method: 'POST',
        url: VOICE_CAPTURE_ROUTE,
        headers: { authorization },
      });
      expect([shot.statusCode, shot.headers['content-type'], shot.rawPayload]).toEqual([
        200,
        'image/png',
        PNG_1X1,
      ]);
      const spoken = await app.inject({
        method: 'POST',
        url: VOICE_TRANSCRIBE_ROUTE,
        headers: { authorization, 'content-type': 'audio/webm' },
        payload: AUDIO,
      });
      expect([spoken.statusCode, spoken.json()]).toEqual([503, { error: VOICE_NO_KEY_REASON }]);
      expect(vi.mocked(createNodeVoice)).not.toHaveBeenCalled();
      expect(fakes.fakes.calls('cua-driver')).toHaveLength(1);
      expect(fakes.groq.requests).toEqual([]);
    } finally {
      await app.close();
      vi.mocked(createNodeVoice).mockImplementation(actual.createNodeVoice);
    }
  });
});

describe('rust voice stub: capture file lifetime', () => {
  it('TC-CONF-VOICE-11 Node names the capture file and removes it when Rust never answers', async () => {
    const calls: unknown[][] = [];
    // Rust wrote the capture, then the reply was lost (deadline or a dropped pipe).
    const client = {
      call: async (method: string, args: unknown[]) => {
        calls.push([method, ...args]);
        fs.writeFileSync(args[0] as string, PNG_1X1);
        throw new Error('rpc connection closed');
      },
    } as unknown as RustRpcClient;
    await expect(rustVoice(client).captureScreen()).rejects.toThrow('rpc connection closed');
    expect(calls).toHaveLength(1);
    const [method, file] = calls[0] as [string, string];
    expect(method).toBe('voice.captureScreen');
    expect([path.dirname(file), CAPTURE_NAME.test(path.basename(file))]).toEqual([
      os.tmpdir(),
      true,
    ]);
    expect(fs.existsSync(file)).toBe(false);
  });
});
