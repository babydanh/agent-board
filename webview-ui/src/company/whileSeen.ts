/** For a timer that asks the engine something: a window nobody can see asks nothing. */
export const whileSeen = (work: () => void) => (): void => {
  if (!document.hidden) work();
};
