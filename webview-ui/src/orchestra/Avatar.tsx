import { LOOKS, OWN_FACES } from './constants.js';

export function Avatar({ look }: { look: number }) {
  const index = look % LOOKS;
  return (
    <svg className="face" data-look={index} viewBox="0 0 48 48" aria-hidden="true">
      <rect width="48" height="48" rx="12" />
      <use href={index < OWN_FACES ? `#look-${index}` : '#look-plain'} />
    </svg>
  );
}
