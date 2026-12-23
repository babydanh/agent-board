import { useEffect, useRef, useState } from 'react';

import type { CreateFormProps } from '../features.js';
import { useClient } from '../hooks.js';
import { savesOf } from './images.js';
import { useDesktop } from './useDesktop.js';

interface ButtonProps {
  busy: boolean;
  error: string;
  onPick: () => void;
}

export function FolderButton({ busy, error, onPick }: ButtonProps) {
  return (
    <>
      <button type="button" className="b" disabled={busy} onClick={onPick}>
        {busy ? 'Đang chọn…' : 'Chọn thư mục…'}
      </button>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

/** The folder dialog of Windows, beside typing the path. */
export default function CreateForm({ setFolder }: CreateFormProps) {
  const client = useClient();
  const [desktop] = useDesktop();
  const [state, setState] = useState({ busy: false, error: '' });
  const shown = useRef(false);
  useEffect(() => {
    shown.current = true;
    return () => {
      shown.current = false;
    };
  }, []);
  if (!desktop?.canPickFolder) return null;
  const pick = async () => {
    setState({ busy: true, error: '' });
    savesOf(client).picking = true;
    const result = await client.request('desktop.pickFolder', {});
    savesOf(client).picking = false;
    // The dialog may outlive the form.
    if (!shown.current) return;
    setState({ busy: false, error: result.ok ? '' : result.message });
    if (result.ok && result.data.folder) setFolder(result.data.folder);
  };
  return <FolderButton {...state} onPick={() => void pick()} />;
}
