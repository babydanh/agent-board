import type { OrchestraEngine, OrchestraEngineInfo } from '../../../../core/src/orchestra.js';

interface Props {
  engines: OrchestraEngineInfo[];
  engine: OrchestraEngine;
}

export function EngineField({ engines, engine }: Props) {
  const note = engines.find((one) => one.id === engine)?.note;
  return (
    <>
      <label>
        Chạy bằng
        <select className="fi" name="engine">
          {engines.map((one) => (
            <option key={one.id} value={one.id} disabled={!one.installed}>
              {one.name}
            </option>
          ))}
        </select>
      </label>
      {note && <small>{note}</small>}
    </>
  );
}
