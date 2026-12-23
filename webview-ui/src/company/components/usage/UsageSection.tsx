/**
 * UsageSection: the frame each usage tab shares. It shows a loading note while its report is in
 * flight and a failed refresh inline. A tab that already holds data keeps showing it.
 */

import type { ReactNode } from 'react';

interface UsageSectionProps {
  hasData: boolean;
  loading: boolean;
  errorMessage: string | null;
  children: ReactNode;
}

export function UsageSection({ hasData, loading, errorMessage, children }: UsageSectionProps) {
  return (
    <div className="flex min-w-0 flex-col gap-4">
      {loading && (
        <span role="status" className="ui-meta">
          Đang tải…
        </span>
      )}
      {errorMessage !== null && (
        <p role="alert" className="ui-note" data-tone="bad">
          {errorMessage}
          {hasData ? ' Đang hiện dữ liệu lần trước.' : ''}
        </p>
      )}
      {hasData ? (
        children
      ) : !loading && errorMessage === null ? (
        <p className="ui-meta">Chưa có dữ liệu.</p>
      ) : null}
    </div>
  );
}
