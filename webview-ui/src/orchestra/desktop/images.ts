import {
  IMAGE_SAVE_FALLBACK,
  IMAGE_SIZE_NOTICE,
  IMAGE_TYPE_NOTICE,
  imageFiles,
  PROMPT_IMAGE_MAX_BYTES,
  PROMPT_IMAGE_TYPES,
  withImagePath,
} from '../../company/promptImages.js';
import { draftKey, type OrchestraClient, type Result } from '../client.js';

export interface SaveState {
  saving: boolean;
  error: string;
}

/** Whom the message box writes to. */
interface Receiver {
  id: string;
  jobId?: string;
}

/** Keeps an image on this computer; its path is what the agent opens. */
async function save(client: OrchestraClient, file: File): Promise<Result<string>> {
  if (!PROMPT_IMAGE_TYPES.has(file.type)) return { ok: false, message: IMAGE_TYPE_NOTICE };
  if (file.size > PROMPT_IMAGE_MAX_BYTES) return { ok: false, message: IMAGE_SIZE_NOTICE };
  const upload = await client.upload(new Uint8Array(await file.arrayBuffer()));
  if (!upload.ok) return upload;
  const params = { upload: upload.data, mime: file.type };
  const saved = await client.request('desktop.saveImage', params);
  return saved.ok ? { ok: true, data: saved.data.path } : saved;
}

const IDLE: SaveState = { saving: false, error: '' };
const PICKING = 'Đóng hộp chọn thư mục rồi dán lại';
const SENDING = 'Đang gửi tin, dán lại sau';

/**
 * The images on their way, by the draft they are for: several forms write to the same draft, and a
 * form may go while one is saved.
 */
class Saves {
  private readonly states = new Map<string, SaveState>();
  private readonly waiting = new Map<string, number>();
  private readonly listeners = new Set<() => void>();
  /** The server answers one request at a time, and the folder dialog may stay open for long. */
  picking = false;
  private last: Promise<void> = Promise.resolve();

  private readonly client: OrchestraClient;

  constructor(client: OrchestraClient) {
    this.client = client;
  }

  state(key: string): SaveState {
    return this.states.get(key) ?? IDLE;
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  put(key: string, state: SaveState): void {
    this.states.set(key, state);
    this.listeners.forEach((listener) => listener());
  }

  /** One after the other. The message waits for all of them. */
  keep(to: Receiver, files: File[]): void {
    const key = draftKey(to.id, to.jobId);
    if (files.length === 0) return this.put(key, { ...this.state(key), error: IMAGE_TYPE_NOTICE });
    if (this.picking) return this.put(key, { ...this.state(key), error: PICKING });
    if (this.client.getState().drafts[key]?.busy) return this.put(key, { ...IDLE, error: SENDING });
    const before = this.state(key);
    this.waiting.set(key, (this.waiting.get(key) ?? 0) + 1);
    this.put(key, { saving: true, error: before.saving ? before.error : '' });
    this.last = this.last
      .then(() => this.keepNow(to, files))
      .then((error) => {
        const waiting = this.waiting.get(key)! - 1;
        this.waiting.set(key, waiting);
        this.put(key, { saving: waiting > 0, error: error || this.state(key).error });
      });
  }

  /** Puts the paths into the text as it is by then; returns what went wrong. */
  private async keepNow({ id, jobId }: Receiver, files: File[]): Promise<string> {
    let error = '';
    for (const file of files) {
      const saved = await save(this.client, file).catch(() => null);
      if (saved?.ok) {
        const text = this.client.getState().drafts[draftKey(id, jobId)]?.text ?? '';
        this.client.setDraft(id, jobId, withImagePath(text, saved.data));
      } else error = saved?.message ?? IMAGE_SAVE_FALLBACK;
    }
    return error;
  }
}

const all = new WeakMap<OrchestraClient, Saves>();

export function savesOf(client: OrchestraClient): Saves {
  const saves = all.get(client) ?? new Saves(client);
  all.set(client, saves);
  return saves;
}

/** Takes the images pasted into or dropped on the message form that writes to `to`. */
export function takeImages(form: HTMLFormElement, saves: Saves, to: Receiver): () => void {
  const key = draftKey(to.id, to.jobId);
  const events = new AbortController();
  const on = <K extends keyof HTMLElementEventMap>(
    type: K,
    listener: (event: HTMLElementEventMap[K]) => void,
  ) => form.addEventListener(type, listener, { signal: events.signal });
  on('paste', (event) => {
    const files = imageFiles(Array.from(event.clipboardData?.files ?? []));
    // A copied table brings a picture of itself: its text is what is meant.
    if (files.length === 0 || event.clipboardData?.getData('text/plain')) return;
    event.preventDefault();
    saves.keep(to, files);
  });
  on('dragover', (event) => {
    if (event.dataTransfer?.types.includes('Files')) event.preventDefault();
  });
  on('drop', (event) => {
    if (!event.dataTransfer?.types.includes('Files')) return;
    event.preventDefault();
    saves.keep(to, imageFiles(Array.from(event.dataTransfer.files)));
  });
  on('submit', (event) => {
    if (!saves.state(key).saving) return saves.put(key, IDLE);
    event.preventDefault();
    event.stopPropagation();
  });
  return () => events.abort();
}
