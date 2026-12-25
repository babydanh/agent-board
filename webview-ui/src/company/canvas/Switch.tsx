/** The mock-up's switch: a button that says whether it is on. */
export function Switch({
  on,
  label,
  onFlip,
}: {
  on: boolean;
  label: string;
  onFlip: (on: boolean) => void;
}) {
  return (
    <button
      type="button"
      className="cv-switch"
      role="switch"
      aria-checked={on}
      aria-label={label}
      title={label}
      onClick={() => onFlip(!on)}
    />
  );
}
