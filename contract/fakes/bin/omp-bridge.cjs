'use strict';
/**
 * Fake omp for a company run (task 3.10, prompt-submit contract): the board starts it as
 * `BUN OMP_CLI_ENTRY --extension <bridge> --model ...` in its PTY. It loads the real bridge
 * extension with a scripted `pi`, starts one session and answers each delivered prompt with one
 * fixed assistant turn, so the board's prompt flow runs end to end with no model and no network.
 * Any other command (usage, ps) is the plain fake omp's. Config keys (omp-bridge.json): reply;
 * scenario "company-chain": each role calls its company tools from the ids in its instruction
 * (Director submits a one-task Contract, Advisor approves it, Worker reports one change, QA runs
 * the approved commands and passes, Judge passes and publishes the report when asked); every
 * call (when it is made) and its answer (under the call's id) are appended to omp-bridge-steps.jsonl
 * in the fakes' state directory.
 */
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { pathToFileURL } = require('node:url');

const args = process.argv.slice(2);
const at = args.indexOf('--extension');
if (at < 0) {
  require('./omp.cjs');
} else {
  const { config } = require('./_common.cjs').start('omp-bridge');
  runSession(path.resolve(args[at + 1]), config);
}

function runSession(extension, config) {
  const reply = config.reply ?? 'fake omp reply';
  const scenario = config.scenario === 'company-chain' ? companyChain : undefined;
  const role = process.env.PIXEL_AGENTS_OMP_BRIDGE_ROLE ?? '';
  const handlers = new Map();
  const tools = new Map();
  let busy = false;
  let calls = 0;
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
  // One company tool call through the extension's own tool; the answer, parsed when it is JSON.
  // Each call is logged when it is made and its answer when it comes back, under one id. A role
  // runs only once an earlier call dispatched it, so the order calls are made in is the chain's
  // own; answers from different role processes land in whatever order the OS delivers them (the
  // Node board answers the Director only after the Advisor it dispatched is already running).
  const call = async (name, payload) => {
    const id = `${process.pid}-${++calls}`;
    const steps = path.join(process.env.CONTRACT_FAKES_STATE, 'omp-bridge-steps.jsonl');
    fs.appendFileSync(steps, JSON.stringify({ id, role, tool: name }) + '\n');
    const tool = tools.get(name);
    const result = tool
      ? await tool.execute(`fake-call-${calls}`, payload, { agent: { kind: 'main' } })
      : { content: [{ type: 'text', text: `${name} is not registered` }], isError: true };
    const text = result.content?.[0]?.text ?? '';
    fs.appendFileSync(steps, JSON.stringify({ id, isError: result.isError === true, text }) + '\n');
    try {
      return JSON.parse(text);
    } catch {
      return text;
    }
  };
  const turn = async (text) => {
    busy = true;
    fire('agent_start', {});
    if (scenario) await scenario(role, text, call).catch(() => undefined);
    fire('message_update', {
      assistantMessageEvent: { type: 'text_delta', delta: reply },
    });
    fire('message_end', {
      message: { role: 'assistant', content: [{ type: 'text', text: reply }] },
    });
    // A turn ends only after its prompt was answered.
    await new Promise((resolve) => setImmediate(resolve));
    busy = false;
    fire('agent_end', {});
  };
  const pi = {
    zod: schema(),
    logger: { debug() {}, info() {}, warn() {}, error() {} },
    registerTool(tool) {
      tools.set(tool.name, tool);
    },
    on(event, handler) {
      handlers.set(event, [...(handlers.get(event) ?? []), handler]);
    },
    sendUserMessage(message) {
      const text = textOf(message);
      // The plain turn speaks before this call returns, so its text is on the pipe ahead of the
      // extension's answer to the prompt and reaches the browser ahead of the command's reply:
      // later, the two would race. A scenario's calls need the answer first.
      if (scenario) setImmediate(() => void turn(text));
      else void turn(text);
    },
  };
  import(pathToFileURL(extension).href).then((module) => {
    (module.default.default ?? module.default)(pi);
    fire('session_start', {});
  });
  // The board stops the run by killing the process; until then the session stays open.
  setInterval(() => {}, 1 << 30);
}

function textOf(message) {
  if (typeof message === 'string') return message;
  const blocks = Array.isArray(message) ? message : (message?.content ?? []);
  return Array.isArray(blocks) ? blocks.map((block) => block?.text ?? '').join('') : '';
}

const list = (value) => value.split(', ').filter((id) => id !== '');

/** The minimal company run, one tool chain per role, keyed on the board's own instruction text. */
async function companyChain(role, text, call) {
  if (role === 'director') {
    const prompt = /Plan the Contract for prompt (\S+)\./.exec(text);
    const profile = /by profileId\):\n- ([^:\s]+):/.exec(text);
    if (!prompt || !profile) return;
    const fragments = [...text.matchAll(/- fragment (\S+) \(chars/g)].map((m) => m[1]);
    const [requirement, phase, task, criterion] = [
      randomUUID(),
      randomUUID(),
      randomUUID(),
      randomUUID(),
    ];
    await call('company_submit_contract', {
      contract: {
        title: 'Standings',
        summary: 'One file.',
        requirements: [
          {
            id: requirement,
            promptId: prompt[1],
            fragmentIds: fragments,
            text: 'Standings',
            kind: 'goal',
            status: 'open',
          },
        ],
        phases: [{ id: phase, title: 'One', ordinal: 0, taskIds: [], acceptanceIds: [criterion] }],
        tasks: [
          {
            id: task,
            phaseId: phase,
            title: 'Write standings',
            requirementIds: [requirement],
            dependsOn: [],
            workstreamId: 'main',
            readScopes: [],
            writeScopes: [
              { path: 'src/standings.txt', kind: 'file', operations: ['create', 'modify'] },
            ],
            sharedResources: [],
            acceptance: [criterion],
            executionMode: 'session',
            routeReason: 'One slice.',
          },
        ],
        acceptance: [
          {
            id: criterion,
            requirementIds: [requirement],
            description: 'The tests pass.',
            kind: 'command',
            required: true,
          },
        ],
        verificationProfiles: { [criterion]: { profileId: profile[1] } },
        assumptions: [],
        decisions: [],
        risks: [],
      },
    });
    return;
  }
  if (role === 'advisor') {
    const review = /Contract \S+, id (\S+), revision (\d+)\. Review this Contract/.exec(text);
    if (!review) return;
    await call('company_architecture_review', {
      contractId: review[1],
      revision: Number(review[2]),
      verdict: 'approve',
      issues: [],
      advisorNotes: [],
    });
    return;
  }
  if (role === 'worker') {
    const work = /Implement task \S+ \(task id (\S+), attempt id ([^)\s]+)\)/.exec(text);
    if (!work) return;
    await call('company_task_result', {
      taskId: work[1],
      attemptId: work[2],
      summary: 'Wrote the standings.',
      changes: [{ path: 'src/standings.txt', kind: 'create', summary: 'The standings.' }],
    });
    return;
  }
  if (role === 'qa') {
    const verify =
      /Verify task \S+ \(task id (\S+), attempt id ([^)\s]+)\)\. Run (.+?) with company_verify\./.exec(
        text,
      );
    const criteria = /Criteria: ([^.]*)\./.exec(text);
    if (!verify || !criteria) return;
    const evidenceIds = [];
    for (const commandId of list(verify[3])) {
      const result = await call('company_verify', {
        taskId: verify[1],
        attemptId: verify[2],
        commandId,
      });
      if (typeof result?.evidenceId === 'string') evidenceIds.push(result.evidenceId);
    }
    await call('company_qa_result', {
      taskId: verify[1],
      attemptId: verify[2],
      verdict: 'pass',
      criterionIds: list(criteria[1]),
      evidenceIds,
      notes: [],
    });
    return;
  }
  if (role === 'judge') {
    const judge =
      /Judge task \S+ \(task id (\S+), attempt id ([^)\s]+)\)\. Evidence: ([^.]*)\. Criteria: ([^.]*)\./.exec(
        text,
      );
    if (judge) {
      await call('company_judge_result', {
        taskId: judge[1],
        attemptId: judge[2],
        verdict: 'pass',
        criterionIds: list(judge[4]),
        evidenceIds: list(judge[3]),
        notes: [],
      });
      return;
    }
    const report = /Contract \S+, id (\S+), revision \d+\. Every task in \S+ is done\./.exec(text);
    if (report) await call('company_report', { contractId: report[1] });
  }
}
