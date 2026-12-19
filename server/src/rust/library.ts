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
import type { RustRpcClient } from './rpcClient.js';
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

/** Built once per client (`rustSlice`): the sockets that have a request in flight, by id. */
export const rustLibrary: ((client: RustRpcClient) => LibrarySeam) | undefined = (client) => {
  const sockets = new Map<string, (message: ServerMessage) => void>();

  client.onNotification('library.reply', (params) => {
    if (!isReply(params)) return;
    // A socket that closed has no entry: its late replies are dropped.
    const send = sockets.get(params.socketId);
    if (send === undefined) return;
    try {
      send(params.message);
    } catch (error) {
      console.warn(`[Pixel Agents] library reply failed: ${(error as Error).message}`);
    }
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
      sockets.set(context.socketId, send);
      client
        .call('library.handle', { socketId: context.socketId, privileged: true, msg })
        .catch(() => send(errorMessage(msg, requestId, LIBRARY_OPERATION_FAILED_REASON)));
      return true;
    },
    socketClosed(socketId) {
      if (!sockets.delete(socketId)) return;
      client.call('library.socketClosed', { socketId }).catch(() => undefined);
    },
    resolveProofPath: (proofId) => client.call<string>('library.resolveProof', { proofId }),
  };
};
