/**
 * Environment the Rust host hands to Node (design §5.1, §5.7): the RPC
 * endpoint and secret, and which services run in Rust.
 */

export const RUST_RPC_ENV = 'PIXEL_AGENTS_RPC';
export const RUST_RPC_SECRET_ENV = 'PIXEL_AGENTS_RPC_SECRET';
export const RUST_SERVICES_ENV = 'PIXEL_AGENTS_RUST_SERVICES';

export interface RustRpcEnv {
  endpoint: string;
  /** Never log it. */
  secret: string;
  services: ReadonlySet<string>;
}

/** `PIXEL_AGENTS_RUST_SERVICES`: comma-separated service names, trimmed, lowercased, deduplicated. */
export function parseRustServices(raw: string | undefined): ReadonlySet<string> {
  const names = (raw ?? '')
    .split(',')
    .map((name) => name.trim().toLowerCase())
    .filter(Boolean);
  return new Set(names);
}

/**
 * Reads the RPC settings and deletes every `PIXEL_AGENTS_RPC*` variable from
 * `env`: Node passes `process.env` to agent children, which must never see
 * the secret. Returns null when the host did not provide an endpoint and secret.
 */
export function takeRustRpcEnv(env: NodeJS.ProcessEnv = process.env): RustRpcEnv | null {
  const endpoint = env[RUST_RPC_ENV];
  const secret = env[RUST_RPC_SECRET_ENV];
  for (const key of Object.keys(env)) if (key.startsWith(RUST_RPC_ENV)) delete env[key];
  if (!endpoint || !secret) return null;
  return { endpoint, secret, services: parseRustServices(env[RUST_SERVICES_ENV]) };
}
