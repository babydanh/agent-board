import type { OrchestraLibraryItem } from '../../../../core/src/orchestra.js';

const SOURCE_WORD = { project: 'dự án', user: 'của bạn', plugin: 'plugin' };

interface Props {
  items: OrchestraLibraryItem[];
  error: string;
  onPick: (name: string) => void;
}

export function CommandList({ items, error, onPick }: Props) {
  if (error) {
    return (
      <p className="err" role="alert">
        {error}
      </p>
    );
  }
  if (items.length === 0) return <p role="status">Không có lệnh nào.</p>;
  return (
    <ul>
      {items.map((item) => (
        <li key={item.itemId}>
          <button type="button" onClick={() => onPick(item.name)}>
            <b>/{item.name}</b>
            <small>{SOURCE_WORD[item.source]}</small>
            <span>{item.description}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}
