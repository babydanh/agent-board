import './desktop.css';

import { useState } from 'react';

import { useClient } from '../hooks.js';
import { StartSwitch } from './StartSwitch.js';
import { useDesktop } from './useDesktop.js';

/** The one setting of the app itself; there only where the app can do it. */
export default function AllView() {
  const client = useClient();
  const [desktop, setDesktop] = useDesktop();
  const [state, setState] = useState({ busy: false, error: '' });
  if (desktop?.startsWithSystem === undefined) return null;
  const turn = async (on: boolean) => {
    setState({ busy: true, error: '' });
    const result = await client.request('desktop.startWithSystem', { on });
    setState({ busy: false, error: result.ok ? '' : result.message });
    if (result.ok) setDesktop({ ...desktop, startsWithSystem: on });
  };
  return <StartSwitch on={desktop.startsWithSystem} {...state} onTurn={(on) => void turn(on)} />;
}
