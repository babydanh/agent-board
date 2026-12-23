/** What follows "/" while a command is being typed; `null` otherwise. */
export const wanted = (text: string): string | null => /^\/(\S*)$/.exec(text)?.[1] ?? null;
