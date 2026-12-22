/**
 * Slice 4, library (task 3.4, token `library`, design §12b.3): the Rust stub factory. An F family:
 * Node keeps the socket, the privilege decision and the synchronous claim; Rust runs the request
 * and each reply comes back as `library.reply {socketId, message}`, which goes out through the
 * socket's own `send`. The proof route's HTTP and bearer check stay in Node.
 */
import type { ServerMessage } from '../../../core/src/messages.js';
import {
  LIBRARY_FALLBACK_REQUEST_ID,
  LIBRARY_OPERATION_FAILED_REASON,
  LIBRARY_REQUEST_TYPES,
} from '../constants.js';
import { errorMessage, type LibraryCommandContext } from '../library/handler.js';
import { registeredWorkItemServices } from '../library/workItemRegistry.js';
import { type RustRpcClient, RustRpcError } from './rpcClient.js';
import type { MessageFamily } from './slices.js';

export interface LibrarySeam extends MessageFamily<LibraryCommandContext> {
  resolveProofPath(proofId: string): Promise<string>;
}

/** A reply of one request, for the socket that asked. */
function isReply(params: unknown): params is { socketId: string; message: ServerMessage } {
  const value = params as { socketId?: unknown; message?: unknown } | null;
  return (
    typeof value?.socketId === 'string' &&
    typeof value.message === 'object' &&
    value.message !== null
  );
}

/** One socket that sent requests: where its replies go and which requests still wait. */
interface SocketRequests {
  send: (message: ServerMessage) => void;
  /** Requests without any reply yet, by request id (the message that asked). */
  waiting: Map<string, Record<string, unknown>>;
  /** Requests this stub already answered with an error: Rust's late replies for them are dropped. */
  answered: Set<string>;
}

function deliver(entry: SocketRequests, message: ServerMessage): void {
  try {
    entry.send(message);
  } catch (error) {
    console.warn(`[Pixel Agents] library reply failed: ${(error as Error).message}`);
  }
}

/** Answers a request that still waits with the generic error, once (design §12b.2: never silence). */
function fail(entry: SocketRequests, requestId: string): void {
  const msg = entry.waiting.get(requestId);
  if (msg === undefined) return;
  entry.waiting.delete(requestId);
  entry.answered.add(requestId);
  deliver(entry, errorMessage(msg, requestId, LIBRARY_OPERATION_FAILED_REASON));
}

/** Built once per client (`rustSlice`): the sockets that have a request in flight, by id. */
export const rustLibrary: ((client: RustRpcClient) => LibrarySeam) | undefined = (client) => {
  const sockets = new Map<string, SocketRequests>();

  client.onNotification('library.reply', (params) => {
    if (!isReply(params)) return;
    // A socket that closed has no entry: its late replies are dropped.
    const entry = sockets.get(params.socketId);
    if (entry === undefined) return;
    const requestId = (params.message as { requestId?: unknown }).requestId;
    if (typeof requestId === 'string') {
      if (entry.answered.has(requestId)) return;
      entry.waiting.delete(requestId);
    }
    deliver(entry, params.message);
  });
  // A reconnect may have lost replies with the old pipe (Rust sent them into it or while it was
  // down): every request still without a reply gets its correlated error now, and Rust's late
  // replies for it are dropped. A resync after dropped notifications lands here too (see tasks.md
  // 3.4 Decision: such a request is answered with the error although its reply was not lost).
  client.onResync(() => {
    for (const entry of sockets.values())
      for (const requestId of [...entry.waiting.keys()]) fail(entry, requestId);
  });
  client.onNotification('library.log', (params) => {
    const message = (params as { message?: unknown } | null)?.message;
    if (typeof message === 'string') console.warn(message);
  });

  // The archive of the work items stays in Node: Rust reads and restores it through these.
  client.handle('library.workItemArchive', () =>
    registeredWorkItemServices().flatMap((service) => service.archivedItems()),
  );
  client.handle('library.workItemRestore', async (params) => {
    const id = (params as { id?: unknown } | null)?.id;
    for (const service of registeredWorkItemServices()) {
      if (service.archivedItems().some((item) => item.id === id)) {
        await service.restore(id as string);
        return true;
      }
    }
    return false;
  });

  return {
    handle(msg, send, context) {
      if (typeof msg.type !== 'string' || LIBRARY_REQUEST_TYPES[msg.type] !== true) return false;
      if (!context.privileged) return false;
      const requestId =
        typeof msg.requestId === 'string' ? msg.requestId : LIBRARY_FALLBACK_REQUEST_ID;
      const entry = sockets.get(context.socketId) ?? {
        send,
        waiting: new Map<string, Record<string, unknown>>(),
        answered: new Set<string>(),
      };
      entry.send = send;
      entry.waiting.set(requestId, msg);
      entry.answered.delete(requestId);
      sockets.set(context.socketId, entry);
      client
        .call('library.handle', { socketId: context.socketId, privileged: true, msg })
        .catch((error: unknown) => {
          // Lost with the pipe: Rust may run it; its reply or the resync after the reconnect answers.
          if (error instanceof RustRpcError && error.code === 'disconnected') return;
          fail(entry, requestId);
        });
      return true;
    },
    socketClosed(socketId) {
      if (!sockets.delete(socketId)) return;
      client.call('library.socketClosed', { socketId }).catch(() => undefined);
    },
    resolveProofPath: (proofId) => client.call<string>('library.resolveProof', { proofId }),
  };
};
