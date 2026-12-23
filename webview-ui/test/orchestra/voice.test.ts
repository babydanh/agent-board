import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import { FEATURES } from '../../src/orchestra/features.js';
import { MicView } from '../../src/orchestra/voice/MicView.js';
import { appended, writeDown } from '../../src/orchestra/voice/write.js';
import { connect, type FakeSocket } from './support.js';

const view = (state: 'idle' | 'consent' | 'recording' | 'writing', note = '') =>
  renderToStaticMarkup(
    createElement(MicView, {
      state,
      note,
      onPress: () => {},
      onAgree: () => {},
      onCancel: () => {},
    }),
  );

type Frame = { commandId: string; type: string; uploadId?: string; params?: object };
const sent = (socket: FakeSocket) => socket.messages().at(-1) as unknown as Frame;
const tick = () => new Promise((resolve) => setImmediate(resolve));

describe('F10 voice', () => {
  it('is loaded from the registry', () => {
    expect(FEATURES.voice.messageBox).toBeTypeOf('function');
  });

  it('says where the sound goes before the first recording, on buttons that do not send', () => {
    const asking = view('consent');
    expect(asking).toContain('Groq');
    expect(asking).toContain('Đồng ý');
    expect(asking).not.toContain('type="submit"');
    expect(view('idle')).not.toContain('Groq');
    expect(view('recording')).toContain('Dừng ghi âm');
    expect(view('writing')).toContain('disabled');
    expect(view('idle', 'Chưa có GROQ_API_KEY')).toContain('Chưa có GROQ_API_KEY');
  });

  it('adds the words after what is written', () => {
    expect(appended('', 'xin chào')).toBe('xin chào');
    expect(appended('làm ', 'đi')).toBe('làm đi');
    expect(appended('làm', '')).toBe('làm');
  });

  it('uploads the recording and asks for its words', async () => {
    const { client, last } = connect([]);
    const result = writeDown(client, new Blob(['ab'], { type: 'audio/webm' }));
    await vi.waitFor(() => expect(sent(last())?.type).toBe('upload'));
    const { uploadId } = sent(last());
    last().receive({ type: 'ack', commandId: sent(last()).commandId });
    await tick();
    expect(sent(last())).toMatchObject({
      type: 'voice.write',
      params: { upload: uploadId, mime: 'audio/webm' },
    });
    last().receive({ type: 'reply', commandId: sent(last()).commandId, data: { text: 'chào' } });
    expect(await result).toEqual({ ok: true, data: { text: 'chào' } });
  });
});
