import './usage.css';

import { type KeyboardEvent, useState } from 'react';

import { useClient, useTopic } from '../hooks.js';
import { Icon } from '../Icon.js';
import { lowestLeft, share } from './left.js';
import { UsageDetails } from './UsageDetails.js';

/** One line in the title bar. The numbers are read only while the details are open. */
export default function TitleBar() {
  const client = useClient();
  const [open, setOpen] = useState(false);
  const [error, setError] = useState('');
  const usage = useTopic('usage', {}, open);
  const summary = usage.data ? `: ${share(lowestLeft(usage.data))}` : '';

  const refresh = async () => {
    const result = await client.request('usage.refresh', {});
    setError(result.ok ? '' : result.message);
    if (result.ok) usage.set(result.data);
  };
  // Escape closes the details, not what is behind them.
  const escape = (event: KeyboardEvent) => {
    if (event.key !== 'Escape' || !open) return;
    event.stopPropagation();
    setOpen(false);
  };

  return (
    <div className="usage" onKeyDown={escape}>
      <button
        type="button"
        className="quiet"
        aria-label={`Hạn mức${summary}`}
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <Icon name="gauge" />
        <span>Hạn mức{summary}</span>
      </button>
      {open && (
        <div className="usagePop" role="group" aria-label="Hạn mức còn lại">
          <UsageDetails usage={usage.data} failed={!!(error || usage.trouble)} />
          {(error || usage.trouble) && (
            <p className="err" role="alert">
              {error || usage.trouble}
            </p>
          )}
          <button type="button" className="b" onClick={() => void refresh()}>
            Đọc lại
          </button>
        </div>
      )}
    </div>
  );
}
