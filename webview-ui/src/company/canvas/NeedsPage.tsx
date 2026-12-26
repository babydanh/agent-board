/**
 * The page of everything that waits, a project at a time: room to read before answering. Each
 * question keeps the id it has in the box, so whichever answers first is the one that counts.
 */

import { type FormEvent, type ReactNode, useState } from 'react';

import type { CommandResult } from '../../orchestra/client.js';

import { answerHere } from './answerHere.js';
import { byProject, type Need } from './needs.js';

/** A remark goes back to the one who asked, as a message. */
function Remark({
  who,
  onSend,
}: {
  who: string;
  onSend: (text: string) => Promise<CommandResult>;
}) {
  const [said, setSaid] = useState<CommandResult>();
  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    const text = String(new FormData(form).get('remark') ?? '').trim();
    if (!text) return;
    const result = await onSend(text);
    setSaid(result);
    // Refused words stay in the box.
    if (result.ok) form.reset();
  };
  return (
    <form className="btns" onSubmit={(event) => void submit(event)}>
      <input
        className="fi"
        name="remark"
        aria-label={`Góp ý cho ${who}`}
        placeholder={`Góp ý cho ${who}`}
        autoComplete="off"
      />
      <button type="submit" className="b">
        Gửi góp ý
      </button>
      {said?.ok === true && <span role="status">Đã gửi</span>}
      {said?.ok === false && <span role="alert">{said.message}</span>}
    </form>
  );
}

export function NeedsPage({
  items,
  answer = answerHere,
  onRemark,
}: {
  items: readonly Need[];
  answer?: (item: Need) => ReactNode;
  onRemark?: (item: Need, text: string) => Promise<CommandResult>;
}) {
  if (items.length === 0) return <p className="cv-needs-none">Không còn gì chờ bạn.</p>;
  return (
    <>
      {byProject(items).map((group) => (
        <section key={group.project} aria-label={group.project}>
          <h3>{group.project}</h3>
          <ul className="cv-needs">
            {group.items.map((item) => (
              <li key={`${item.orchestraId}:${item.ask.id}`}>
                <b>{item.who}</b>
                {answer(item)}
                {onRemark && <Remark who={item.who} onSend={(text) => onRemark(item, text)} />}
              </li>
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}
