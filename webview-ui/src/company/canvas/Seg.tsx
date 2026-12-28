/** Seg: one choice of a few, all in sight. */

import { Switch } from './Switch.js';

interface Props {
  label: string;
  options: readonly { value: string; label: string; disabled?: boolean }[];
  value: string;
  onChange: (value: string) => void;
}

export function Seg({ label, options, value, onChange }: Props) {
  return (
    <div className="cv-seg" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          disabled={option.disabled}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function Toggle({
  label,
  note,
  on,
  onChange,
}: {
  label: string;
  note?: string;
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    <div className="cv-row">
      <span>
        <b>{label}</b>
        {note !== undefined && <small>{note}</small>}
      </span>
      <Switch on={on} label={label} onFlip={onChange} />
    </div>
  );
}
