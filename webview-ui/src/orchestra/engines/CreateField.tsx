import { useEffect, useState } from 'react';

import type { OrchestraEngineInfo } from '../../../../core/src/orchestra.js';
import type { CreateFormProps } from '../features.js';
import { useClient } from '../hooks.js';
import { EngineField } from './views.js';

/** Without an answer there is no field, and the conductor runs on Claude Code. */
export default function CreateField({ engine }: CreateFormProps) {
  const client = useClient();
  const [engines, setEngines] = useState<OrchestraEngineInfo[]>();
  useEffect(() => {
    void client.request('engines.list', {}).then((result) => {
      if (result.ok) setEngines(result.data.engines);
    });
  }, [client]);
  return engines && <EngineField engines={engines} engine={engine} />;
}
