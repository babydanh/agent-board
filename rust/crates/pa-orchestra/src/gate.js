// Loaded into omp by Orchestra. Every tool call is put to the app, which lets the harmless ones
// through by the same rules as for Claude Code. A subagent has no UI of its own, so the main
// session's is kept for it. Without an answer the call is blocked.
export default function (pi) {
  pi.on('session_start', (_event, ctx) => {
    if (!ctx.hasUI) return;
    globalThis.orchestraUi = ctx.ui;
    ctx.ui.notify('orchestra:ready');
  });
  pi.on('tool_call', async (event, ctx) => {
    // The ask tool asks the user itself.
    if (event.toolName === 'ask') return;
    const ui = ctx.hasUI ? ctx.ui : globalThis.orchestraUi;
    const call = { tool: event.toolName, id: event.toolCallId, input: event.input };
    // A subagent's question shows on its job.
    if (ctx.agent?.kind === 'sub') call.agent = ctx.agent.id;
    const allowed = await ui?.confirm('orchestra:gate', JSON.stringify(call));
    if (!allowed) return { block: true, reason: 'The user did not allow this.' };
  });
}
