import { useState } from 'react';

import type { BoardCloudIssue } from '../boardView.js';
import type { CompanyClient } from '../companyClient.js';
import { useCommandDialog } from '../useCommandDialog.js';
import { useNow } from '../useNow.js';
import { cloudIssueLabel } from '../workItemView.js';
import { CompanyButton } from './CompanyButton.js';
import { FolderTag } from './FolderTag.js';

const CLOSE_FALLBACK = 'Không đóng được Issue này.';

export function CloudIssueCard({
  card,
  index,
  client,
}: {
  card: BoardCloudIssue;
  index: number;
  client: CompanyClient;
}) {
  const { issue } = card;
  const now = useNow();
  const command = useCommandDialog(client);
  // Closing is a GitHub write: the first click only asks.
  const [confirming, setConfirming] = useState(false);
  const branch = `omp/issue-${issue.issue}`;

  function close(): void {
    setConfirming(false);
    void command.run(client.closeCloudIssue(card.workspacePath, issue.issue), CLOSE_FALLBACK);
  }

  return (
    <article
      data-testid="cloud-issue-card"
      data-flight-key={`cloud:${issue.issue}`}
      data-lane="cloud"
      data-index={index}
      title={`${issue.title} · ${issue.repo ?? 'repo chưa rõ'}`}
      className="company-card kb"
    >
      <div className="kb-words">
        <a href={issue.url} target="_blank" rel="noreferrer" className="kb-title hover:underline">
          {issue.title}
        </a>
        <span className="kb-meta">
          <span className="tabular-nums">Issue #{issue.issue}</span>
          <span>{cloudIssueLabel(issue, now)}</span>
          {issue.repo && <span>{issue.repo}</span>}
        </span>
        <span className="break-all font-mono text-xs text-text-muted">
          git fetch origin {branch}
        </span>
        {card.folder !== null && <FolderTag identity={card.folder} />}
        {confirming ? (
          <span className="flex flex-wrap items-center gap-1.5 text-xs text-text">
            Đóng Issue trên GitHub? Nhánh {branch} vẫn giữ.
            <CompanyButton
              size="sm"
              variant="danger"
              data-testid="cloud-issue-close-confirm"
              onClick={close}
            >
              Đóng
            </CompanyButton>
            <CompanyButton size="sm" onClick={() => setConfirming(false)}>
              Thôi
            </CompanyButton>
          </span>
        ) : (
          <CompanyButton
            size="sm"
            className="self-start"
            data-testid="cloud-issue-close"
            disabled={command.pending}
            onClick={() => setConfirming(true)}
          >
            {command.pending ? 'Đang đóng…' : 'Đóng Issue'}
          </CompanyButton>
        )}
        {command.notice !== null && (
          <span role="alert" className="text-xs text-danger">
            {command.notice}
          </span>
        )}
      </div>
    </article>
  );
}
