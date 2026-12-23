import type { CreateFormProps } from '../features.js';
import { useAccounts } from './useAccounts.js';
import { AccountField } from './views.js';

export default function CreateField({ engine }: CreateFormProps) {
  const accounts = useAccounts(engine);
  return accounts ? <AccountField accounts={accounts} /> : null;
}
