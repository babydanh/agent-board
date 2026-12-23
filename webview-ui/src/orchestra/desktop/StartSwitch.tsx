interface Props {
  on: boolean;
  busy: boolean;
  error: string;
  onTurn: (on: boolean) => void;
}

export function StartSwitch({ on, busy, error, onTurn }: Props) {
  return (
    <div className="startSwitch">
      <label>
        <input
          type="checkbox"
          checked={on}
          disabled={busy}
          onChange={(event) => onTurn(event.target.checked)}
        />
        Mở cùng Windows
      </label>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
