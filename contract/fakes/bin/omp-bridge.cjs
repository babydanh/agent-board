'use strict';
/**
 * Fake omp for a company run (task 3.10, prompt-submit contract): the board starts it as
 * `BUN OMP_CLI_ENTRY --extension <bridge> --model ...` in its PTY. It loads the real bridge
 * extension with a scripted `pi`, starts one session and answers each delivered prompt with one
 * fixed assistant turn, so the board's prompt flow runs end to end with no model and no network.
 * Any other command (usage, ps) is the plain fake omp's. Config key (omp-bridge.json): reply.
 */
const path = require('node:path');
const { pathToFileURL } = require('node:url');

const args = process.argv.slice(2);
const at = args.indexOf('--extension');
if (at < 0) {
  require('./omp.cjs');
} else {
  const { config } = require('./_common.cjs').start('omp-bridge');
  runSession(path.resolve(args[at + 1]), config.reply ?? 'fake omp reply');
}

function runSession(extension, reply) {
  const handlers = new Map();
  let busy = false;
  const fire = (event, payload) =>
    (handlers.get(event) ?? []).forEach((handler) => handler(payload, ctx));
  const ctx = {
    sessionManager: {
      getSessionId: () => 'fake-native-session',
      getSessionFile: () => undefined,
      getBranch: () => [],
    },
    isIdle: () => !busy,
    hasPendingMessages: () => false,
  };
  const schema = () => new Proxy(function () {}, { get: () => schema, apply: () => schema() });
  const turn = () => {
    busy = true;
    fire('agent_start', {});
    fire('message_update', {
      assistantMessageEvent: { type: 'text_delta', delta: reply },
    });
    fire('message_end', {
      message: { role: 'assistant', content: [{ type: 'text', text: reply }] },
    });
    busy = false;
    fire('agent_end', {});
  };
  const pi = {
    zod: schema(),
    logger: { debug() {}, info() {}, warn() {}, error() {} },
    registerTool() {},
    on(event, handler) {
      handlers.set(event, [...(handlers.get(event) ?? []), handler]);
    },
    sendUserMessage() {
      setImmediate(turn);
    },
  };
  import(pathToFileURL(extension).href).then((module) => {
    (module.default.default ?? module.default)(pi);
    fire('session_start', {});
  });
  // The board stops the run by killing the process; until then the session stays open.
  setInterval(() => {}, 1 << 30);
}
