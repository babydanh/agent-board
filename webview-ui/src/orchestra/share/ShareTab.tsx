import './share.css';

import { useState } from 'react';

import { copyText } from '../../company/clipboard.js';
import type { ConductorProps } from '../features.js';
import { useClient, useTopic } from '../hooks.js';
import { ShareView } from './ShareView.js';

export default function ShareTab({ orchestra }: ConductorProps) {
  const client = useClient();
  const id = orchestra.id;
  const share = useTopic('share', { id });
  const [state, setState] = useState({ busy: false, error: '' });
  const [copied, setCopied] = useState('');

  const start = async (minutes: number) => {
    setState({ busy: true, error: '' });
    const result = await client.request('share.start', { id, minutes });
    if (result.ok) share.set(result.data);
    setState({ busy: false, error: result.ok ? '' : result.message });
  };
  const end = async () => {
    setState({ busy: true, error: '' });
    const result = await client.request('share.end', { id });
    setState({ busy: false, error: result.ok ? '' : result.message });
  };
  const copy = async (url: string) => setCopied((await copyText(url)) ? url : '');

  return (
    <ShareView
      share={share.data}
      error={state.error || share.trouble || ''}
      busy={state.busy}
      copied={!!copied && copied === share.data?.url}
      onStart={(minutes) => void start(minutes)}
      onEnd={() => void end()}
      onCopy={(url) => void copy(url)}
    />
  );
}
