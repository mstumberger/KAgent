// What the harness did, for the suite to read, and what the suite tells the fakes to answer.
declare global {
  interface Window {
    __log: unknown[];
    __refuse?: boolean;
    __loadFails?: boolean;
  }
}

window.__log = [];

export const log = (what: string, value?: unknown) => {
  window.__log.push([what, value]);
};

/** A save that is accepted unless the suite set `__refuse`. */
export const answer = (what: string, value?: unknown): Promise<boolean> => {
  log(what, value);
  return Promise.resolve(!window.__refuse);
};
