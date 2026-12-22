export type Handler = (params: Record<string, unknown>) => unknown;

export interface RecordedRequest {
  readonly method: string;
  readonly params: Record<string, unknown>;
}

export declare class ReplyError extends Error {
  readonly code: string;
  constructor(code: string);
}

export declare class FakeHerdr {
  readonly endpoint: string;
  readonly requests: RecordedRequest[];
  get subscriberCount(): number;
  get openCount(): number;
  listen(): Promise<void>;
  close(): Promise<void>;
  reply(method: string, handler: Handler): void;
  requestsTo(method: string): RecordedRequest[];
  until(predicate: () => boolean): Promise<void>;
  push(event: string, data: unknown): void;
  startSubscription(event: string): void;
  dropSubscribers(): void;
}
