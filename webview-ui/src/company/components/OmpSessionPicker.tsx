/**
 * OmpSessionPicker: the list `/resume` opens over the composer.
 *
 * It shows the omp sessions saved in the folder the board points at. Choosing a
 * row resumes that session on the board. `resumeListView` has already decided
 * which of the three states this is, so the component only draws it.
 */

import type { OmpSessionEntry } from '../../../../core/src/messages.js';
import {
  formatSessionSize,
  formatUpdatedAt,
  type ResumeListView,
  resumeRowTitle,
} from '../composerRouting.js';
import { AgentFace } from './AgentFace.js';
import { Chip, RowWords } from './ui.js';

export interface OmpSessionPickerProps {
  view: ResumeListView;
  onChoose: (entry: OmpSessionEntry) => void;
}

export function OmpSessionPicker({ view, onChoose }: OmpSessionPickerProps) {
  return (
    <ul
      className="ui-list mb-1 max-h-56 overflow-auto rounded-xl bg-raised p-1"
      data-testid="resume-picker"
    >
      {view.kind === 'loading' && (
        <li className="px-2 py-1 text-xs text-text-muted">Đang tải danh sách phiên…</li>
      )}
      {view.kind === 'failed' && (
        <li className="ui-note" data-tone="warn">
          {view.message}
        </li>
      )}
      {view.kind === 'ready' && view.entries.length === 0 && (
        <li className="px-2 py-1 text-xs text-text-muted">
          Thư mục này chưa có phiên omp nào đã lưu.
        </li>
      )}
      {view.kind === 'ready' &&
        view.entries.map((entry) => (
          <li key={entry.file}>
            <button type="button" onClick={() => onChoose(entry)} className="ui-row hover:bg-hover">
              <RowWords
                lead={
                  <AgentFace
                    id={entry.boardSessionId ?? entry.file}
                    tone={entry.boardSessionId === undefined ? 'parked' : 'idle'}
                  />
                }
                name={resumeRowTitle(entry)}
              />
              <span className="ui-trail text-xs text-text-muted tabular-nums">
                <span>{formatUpdatedAt(entry.updatedAt)}</span>
                <span>{formatSessionSize(entry.sizeBytes)}</span>
                {entry.boardSessionId !== undefined && <Chip tone="good">đang mở</Chip>}
              </span>
            </button>
          </li>
        ))}
    </ul>
  );
}
