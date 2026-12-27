/** What the app itself saw that proves a job, newest first: not what the worker claims. */

import type { JobProps } from '../features.js';

export default function Tab({ job }: JobProps) {
  const proofs = [...(job.proofs ?? [])].reverse();
  if (proofs.length === 0) return <p className="none">Chưa có bằng chứng nào.</p>;
  return (
    <ol className="pane proofs">
      {proofs.map((proof, i) => (
        <li key={proofs.length - i}>
          <p>
            <b className={proof.ok ? 'add' : 'del'}>{proof.ok ? 'Đạt' : 'Hỏng'}</b>
            {proof.exit !== undefined && ` · mã thoát ${proof.exit}`}
            {` · ${new Date(proof.at).toLocaleString('vi-VN')}`}
          </p>
          {proof.command && <pre className="cmd">{proof.command}</pre>}
          {proof.text && <pre className="cmd">{proof.text}</pre>}
          {proof.file && <p>{proof.file}</p>}
        </li>
      ))}
    </ol>
  );
}
