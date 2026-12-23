import {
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

/**
 * Takes the images pasted into or dropped on a message form. The path goes into the text as it is by
 * then, of the one it was meant for, and the message waits for it.
 */
export function takeImages(
  form: HTMLFormElement,
  client: OrchestraClient,
  receiver: () => Receiver,
  onState: (state: SaveState) => void,
): () => void {
  let saving = false;
  const draftOf = ({ id, jobId }: Receiver) => client.getState().drafts[draftKey(id, jobId)];

  const keep = async (files: File[]) => {
    const to = receiver();
    if (saving || draftOf(to)?.busy) return;
    saving = true;
    onState({ saving, error: '' });
    let error = files.length ? '' : IMAGE_TYPE_NOTICE;
    for (const file of files) {
      const saved = await save(client, file);
      if (saved.ok) {
        client.setDraft(to.id, to.jobId, withImagePath(draftOf(to)?.text ?? '', saved.data));
      } else error = saved.message;
    }
    saving = false;
    onState({ saving, error });
  };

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
    void keep(files);
  });
  on('dragover', (event) => {
    if (event.dataTransfer?.types.includes('Files')) event.preventDefault();
  });
  on('drop', (event) => {
    if (!event.dataTransfer?.types.includes('Files')) return;
    event.preventDefault();
    void keep(imageFiles(Array.from(event.dataTransfer.files)));
  });
  on('submit', (event) => {
    if (!saving) return;
    event.preventDefault();
    event.stopPropagation();
  });
  return () => events.abort();
}
