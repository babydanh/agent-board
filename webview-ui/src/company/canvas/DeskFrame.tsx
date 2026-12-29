/**
 * DeskFrame: a page a program made, shown without any right but to run its scripts. It is not
 * trusted: it gets neither this origin nor windows, forms or the address bar.
 */

import type { OrchestraDeskItem } from '../../../../core/src/orchestra.js';
import { Icon } from '../components/Icon.js';
import { aloneHref, pageHref } from './deskQueue.js';

export function DeskFrame({ page }: { page: NonNullable<OrchestraDeskItem['page']> }) {
  const href = pageHref(page.url);
  if (href === undefined) {
    return (
      <p className="cv-error" role="alert">
        Không mở “{page.title}”: địa chỉ không phải trang của ứng dụng.
      </p>
    );
  }
  return (
    <figure className="cv-desk-page">
      <figcaption>
        <b>{page.title}</b>
        <a className="cv-desk-b" href={aloneHref(href)} target="_blank" rel="noopener noreferrer">
          <Icon name="external" /> Mở riêng
        </a>
      </figcaption>
      <iframe sandbox="allow-scripts" referrerPolicy="no-referrer" src={href} title={page.title} />
    </figure>
  );
}
