// The library's browse knob: a DJ controller moves the picked track up and down the
// list on show, as the arrow keys do. The track table on screen registers itself.

type Browser = (step: number) => void;

let current: Browser | null = null;

/** The table on show takes the knob; the returned function gives it back. */
export function registerBrowser(b: Browser): () => void {
  current = b;
  return () => {
    if (current === b) current = null;
  };
}

/** Moves the pick `step` rows (down is positive). False when no library is on show. */
export function browse(step: number): boolean {
  if (!current) return false;
  current(step);
  return true;
}

export const canBrowse = () => current !== null;
