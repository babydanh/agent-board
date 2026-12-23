import './desktop.css';

import { useEffect, useRef, useState } from 'react';

import type { CreateFormProps } from '../features.js';
import { useClient } from '../hooks.js';
import { Icon } from '../Icon.js';
import { useDesktop } from './useDesktop.js';

interface ButtonProps {
  busy: boolean;
  error: string;
  onPick: () => void;
}

export function FolderButton({ busy, error, onPick }: ButtonProps) {
  return (
    <>
      <button
        type="button"
        className="b pickFolder"
        title="Chọn thư mục"
        aria-label="Chọn thư mục"
        disabled={busy}
        onClick={onPick}
      >
        <Icon name="folder" />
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
export default function Folder({ setFolder }: CreateFormProps) {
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
    const result = await client.request('desktop.pickFolder', {});
    // The dialog may outlive the form.
    if (!shown.current) return;
    setState({ busy: false, error: result.ok ? '' : result.message });
    if (result.ok && result.data.folder) setFolder(result.data.folder);
  };
  return <FolderButton {...state} onPick={() => void pick()} />;
}
