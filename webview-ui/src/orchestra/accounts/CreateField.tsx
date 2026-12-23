import type { CreateFormProps } from '../features.js';
import { useAccounts } from './useAccounts.js';
import { AccountField } from './views.js';

export default function CreateField({ engine }: CreateFormProps) {
  const list = useAccounts(engine);
  return list ? <AccountField {...list} /> : null;
}
