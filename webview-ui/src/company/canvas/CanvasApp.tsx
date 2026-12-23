import { useState } from 'react';

import { ConnectionIndicator } from '../../components/ConnectionIndicator.js';
import { transport } from '../../transport/index.js';
import { CompanyClient } from '../companyClient.js';
import { folderPrefsStorage } from '../folderPrefs.js';
import { useCompanyTransport } from '../useCompanyTransport.js';
import { CanvasShell } from './CanvasShell.js';

/** The canvas page: the Board's own client and stores behind the canvas frame. */
export function CanvasApp() {
  const [company] = useState(() => new CompanyClient(transport, folderPrefsStorage()));
  useCompanyTransport(company);
  return (
    <div className="relative h-full w-full overflow-hidden">
      <CanvasShell client={company} />
      <ConnectionIndicator />
    </div>
  );
}
