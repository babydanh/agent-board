import { appendFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { afterEach, describe, expect, it } from 'vitest';

import {
  createTranscriptProgress,
  progressOfTodo,
  requestFromTranscriptLine,
  todoFromTranscriptLine,
} from '../src/projects/sessionProgress.js';

function ompTodoLine(tasks: { content: string; status: string; blocker?: string }[]): string {
  return JSON.stringify({
    type: 'message',
    message: {
      role: 'toolResult',
      toolName: 'todo',
      content: [{ type: 'text', text: '…' }],
      details: { op: 'done', phases: [{ name: 'Pha', tasks }] },
    },
  });
}

function claudeTodoLine(todos: { content: string; status: string }[]): string {
  return JSON.stringify({
    type: 'assistant',
    message: {
      role: 'assistant',
      content: [
        {
          type: 'tool_use',
          id: 't1',
          name: 'TodoWrite',
          input: { todos: todos.map((todo) => ({ ...todo, activeForm: todo.content })) },
        },
      ],
    },
  });
}

describe('todoFromTranscriptLine / progressOfTodo', () => {
  it('reads an omp todo result: done of total without abandoned tasks, the task in hand, the blocked one with its reason', () => {
    const todo = todoFromTranscriptLine(
      ompTodoLine([
        { content: 'Sửa API', status: 'completed' },
        { content: 'Sửa Web', status: 'in_progress' },
        { content: 'Gộp main', status: 'blocked', blocker: 'chờ người dùng cho phép' },
        { content: 'Bỏ', status: 'abandoned' },
      ]),
    );
    expect(todo && progressOfTodo(todo)).toEqual({
      done: 1,
      total: 3,
      current: 'Sửa Web',
      blocked: 'Gộp main: chờ người dùng cho phép',
    });
  });

  it('reads a Claude Code TodoWrite call, and names the next pending task when none is in progress', () => {
    const todo = todoFromTranscriptLine(
      claudeTodoLine([
        { content: 'Viết test', status: 'completed' },
        { content: 'Chạy test', status: 'pending' },
      ]),
    );
    expect(todo && progressOfTodo(todo)).toEqual({ done: 1, total: 2, current: 'Chạy test' });
  });

  it('ignores other lines and an empty list', () => {
    expect(
      todoFromTranscriptLine('{"type":"message","message":{"role":"user","content":"todo"}}'),
    ).toBeUndefined();
    expect(progressOfTodo({ phases: [{ name: 'Pha', tasks: [] }] })).toBeUndefined();
  });
});

describe('requestFromTranscriptLine', () => {
  it('reads what the user typed in omp and Claude Code, and nothing an agent, a tool or a wrapper wrote', () => {
    const omp = (attribution: string, text: string) =>
      JSON.stringify({
        type: 'message',
        message: { role: 'user', content: [{ type: 'text', text }], attribution },
      });
    const claude = (content: unknown, extra: Record<string, unknown> = {}) =>
      JSON.stringify({ type: 'user', ...extra, message: { role: 'user', content } });
    expect(requestFromTranscriptLine(omp('user', '  sửa  nút\n đăng nhập '))).toBe(
      'sửa nút đăng nhập',
    );
    expect(requestFromTranscriptLine(omp('agent', 'thông báo hệ thống'))).toBeUndefined();
    expect(requestFromTranscriptLine(claude('thêm popup'))).toBe('thêm popup');
    expect(
      requestFromTranscriptLine(claude([{ type: 'tool_result', content: 'ok' }])),
    ).toBeUndefined();
    expect(
      requestFromTranscriptLine(claude('<command-name>/clear</command-name>')),
    ).toBeUndefined();
    expect(
      requestFromTranscriptLine(claude('<system-reminder>nhắc</system-reminder>')),
    ).toBeUndefined();
    // A prompt that opens with markup is still what the user asked.
    expect(requestFromTranscriptLine(claude('<div> này lệch, sửa giúp'))).toBe(
      '<div> này lệch, sửa giúp',
    );
    expect(
      requestFromTranscriptLine(claude('việc của subagent', { isSidechain: true })),
    ).toBeUndefined();
    expect(requestFromTranscriptLine(claude('x'.repeat(400)))?.length).toBe(300);
  });

  it("skips what Claude Code writes as a user turn, the summary after a full context and a peer session's message, and unwraps pasted text", () => {
    const claude = (content: string, extra: Record<string, unknown> = {}) =>
      JSON.stringify({ type: 'user', ...extra, message: { role: 'user', content } });
    expect(
      requestFromTranscriptLine(
        claude('This session is being continued from a previous conversation…', {
          isCompactSummary: true,
          isVisibleInTranscriptOnly: true,
        }),
      ),
    ).toBeUndefined();
    expect(
      requestFromTranscriptLine(
        claude(
          'Another Claude session sent a message: <agent-message from="a1">xong</agent-message>',
          { isMeta: true, turnOrigin: 'peer' },
        ),
      ),
    ).toBeUndefined();
    expect(
      requestFromTranscriptLine(
        claude('<pasted_content id="f1d4">\nKhảo sát luồng sửa VĐV\n</pasted_content> làm đi', {
          promptSource: 'typed',
        }),
      ),
    ).toBe('Khảo sát luồng sửa VĐV làm đi');
    expect(
      requestFromTranscriptLine(
        claude('<task-notification><task-id>b1</task-id></task-notification>', {
          promptSource: 'system',
          origin: { kind: 'task-notification' },
        }),
      ),
    ).toBeUndefined();
    expect(
      requestFromTranscriptLine(claude('[Request interrupted by user for tool use]')),
    ).toBeUndefined();
    expect(requestFromTranscriptLine(claude('rồi lên staging', { promptSource: 'queued' }))).toBe(
      'rồi lên staging',
    );
  });
});

describe('createTranscriptProgress', () => {
  let dir = '';
  afterEach(() => {
    if (dir !== '') rmSync(dir, { recursive: true, force: true });
  });

  it('keeps the newest list, reads only what was appended, and waits for a half-written line', async () => {
    dir = mkdtempSync(join(tmpdir(), 'progress-'));
    const file = join(dir, 'session.jsonl');
    writeFileSync(
      file,
      `${ompTodoLine([
        { content: 'A', status: 'in_progress' },
        { content: 'B', status: 'pending' },
      ])}\n{"type":"x"}\n`,
    );
    const read = createTranscriptProgress();
    expect(await read(file)).toEqual({ progress: { done: 0, total: 2, current: 'A' } });

    const next = ompTodoLine([
      { content: 'A', status: 'completed' },
      { content: 'B', status: 'in_progress' },
    ]);
    appendFileSync(file, next.slice(0, 40));
    expect(await read(file)).toEqual({ progress: { done: 0, total: 2, current: 'A' } });
    appendFileSync(file, `${next.slice(40)}\n`);
    expect(await read(file)).toEqual({ progress: { done: 1, total: 2, current: 'B' } });
    // The first thing the user typed is the session's task; a later message travels as the newest.
    const typed = (text: string) =>
      `${JSON.stringify({ type: 'message', message: { role: 'user', content: [{ type: 'text', text }], attribution: 'user' } })}\n`;
    appendFileSync(file, typed('sửa popup'));
    expect(await read(file)).toEqual({
      progress: { done: 1, total: 2, current: 'B' },
      request: 'sửa popup',
      recentRequests: ['sửa popup'],
    });
    appendFileSync(file, typed('làm tiếp'));
    expect(await read(file)).toEqual({
      progress: { done: 1, total: 2, current: 'B' },
      request: 'sửa popup',
      lastRequest: 'làm tiếp',
      recentRequests: ['làm tiếp', 'sửa popup'],
    });
    // The hover card lists the five newest messages, newest first.
    for (const text of ['a', 'b', 'c', 'd']) appendFileSync(file, typed(text));
    expect((await read(file)).recentRequests).toEqual(['d', 'c', 'b', 'a', 'làm tiếp']);

    expect(await read(join(dir, 'missing.jsonl'))).toEqual({});
  });

  it('reads a long transcript from its tail, and skips a line too long to be a todo list', async () => {
    dir = mkdtempSync(join(tmpdir(), 'progress-'));
    const file = join(dir, 'session.jsonl');
    const old = ompTodoLine([{ content: 'Cũ', status: 'in_progress' }]);
    const recent = ompTodoLine([{ content: 'Mới', status: 'in_progress' }]);
    writeFileSync(file, `${old}\n${'x'.repeat(5000)}\n${recent}\n`);
    const read = createTranscriptProgress({ tailBytes: recent.length + 200, maxLineBytes: 1000 });
    expect(await read(file)).toEqual({ progress: { done: 0, total: 1, current: 'Mới' } });

    appendFileSync(
      file,
      `${'y'.repeat(3000)}\n${ompTodoLine([{ content: 'Mới', status: 'completed' }])}\n`,
    );
    expect(await read(file)).toEqual({ progress: { done: 1, total: 1 } });
  });

  it('reports a session whose last agent turn ended on an error, such as a usage limit, until the agent answers again', async () => {
    dir = mkdtempSync(join(tmpdir(), 'progress-'));
    const file = join(dir, 'session.jsonl');
    const limit = "You've hit your session limit · resets 8:50pm (Asia/Bangkok)";
    const claudeError = JSON.stringify({
      type: 'assistant',
      isApiErrorMessage: true,
      error: 'rate_limit',
      message: { role: 'assistant', content: [{ type: 'text', text: limit }] },
    });
    const notice = JSON.stringify({
      type: 'user',
      promptSource: 'system',
      message: { role: 'user', content: '<task-notification>xong</task-notification>' },
    });
    writeFileSync(
      file,
      `${claudeTodoLine([{ content: 'A', status: 'in_progress' }])}\n${claudeError}\n${notice}\n`,
    );
    const read = createTranscriptProgress();
    expect(await read(file)).toEqual({
      progress: { done: 0, total: 1, current: 'A' },
      interrupted: limit,
    });
    appendFileSync(
      file,
      `${JSON.stringify({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: 'Làm tiếp' }] } })}\n`,
    );
    expect(await read(file)).toEqual({
      progress: { done: 0, total: 1, current: 'A' },
      lastReply: 'Làm tiếp',
    });

    const omp = (stopReason: string, errorMessage?: string) =>
      `${JSON.stringify({ type: 'message', message: { role: 'assistant', content: [], stopReason, ...(errorMessage === undefined ? {} : { errorMessage }) } })}\n`;
    appendFileSync(
      file,
      omp(
        'error',
        'Codex error event: The usage limit has been reached (code=usage_limit_reached)',
      ),
    );
    expect(await read(file)).toMatchObject({
      interrupted: 'Codex error event: The usage limit has been reached (code=usage_limit_reached)',
    });
    // A retry that answers clears it, and a turn the user stopped is no cut-off.
    appendFileSync(file, `${omp('stop')}${omp('aborted', 'Interrupted by user')}`);
    expect(await read(file)).not.toHaveProperty('interrupted');
  });

  it('finds the first request at the head of a transcript read only from its tail', async () => {
    dir = mkdtempSync(join(tmpdir(), 'progress-'));
    const file = join(dir, 'session.jsonl');
    const typed = (text: string) =>
      JSON.stringify({ type: 'user', message: { role: 'user', content: text } });
    writeFileSync(file, `${typed('việc ban đầu')}\n${'x'.repeat(5000)}\n${typed('câu gần đây')}\n`);
    const read = createTranscriptProgress({ tailBytes: 200, maxLineBytes: 1000 });
    expect(await read(file)).toEqual({
      request: 'việc ban đầu',
      lastRequest: 'câu gần đây',
      recentRequests: ['câu gần đây'],
    });
  });

  it("keeps the agent's newest answer with text, never a tool call, a subagent's line or an API error", async () => {
    dir = mkdtempSync(join(tmpdir(), 'progress-'));
    const file = join(dir, 'session.jsonl');
    const omp = (text: string) =>
      JSON.stringify({
        type: 'message',
        message: { role: 'assistant', content: [{ type: 'text', text }] },
      });
    const sidechain = JSON.stringify({
      type: 'assistant',
      isSidechain: true,
      message: { role: 'assistant', content: [{ type: 'text', text: 'subagent nói' }] },
    });
    const apiError = JSON.stringify({
      type: 'assistant',
      isApiErrorMessage: true,
      message: { role: 'assistant', content: [{ type: 'text', text: 'rate limit' }] },
    });
    writeFileSync(
      file,
      `${omp('Đã sửa xong popup, test 12/12 PASS.')}\n${claudeTodoLine([{ content: 'A', status: 'completed' }])}\n${sidechain}\n${apiError}\n`,
    );
    const read = createTranscriptProgress();
    expect((await read(file)).lastReply).toBe('Đã sửa xong popup, test 12/12 PASS.');

    appendFileSync(file, `${omp('x'.repeat(5000))}\n`);
    const long = (await read(file)).lastReply ?? '';
    expect(long).toHaveLength(1200);
    expect(long.endsWith('…')).toBe(true);
  });
});
