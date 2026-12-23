import type { OrchestraClient, Result } from '../client.js';

/** The words a recording holds: uploaded, then written down by the server. */
export async function writeDown(
  client: OrchestraClient,
  sound: Blob,
): Promise<Result<{ text: string }>> {
  const upload = await client.upload(new Uint8Array(await sound.arrayBuffer()));
  if (!upload.ok) return upload;
  const mime = sound.type || 'audio/webm';
  return client.request('voice.write', { upload: upload.data, mime });
}

export function appended(text: string, words: string): string {
  if (!words) return text;
  return text.trim() ? `${text.trimEnd()} ${words}` : words;
}
