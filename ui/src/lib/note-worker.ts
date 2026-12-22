import type { Formatted, Job, Reply } from "./note-format";

/** How long one note may take. Real ones take well under a second. */
export const DEADLINE_MS = 4000;
/** How much longer a note may take once nobody is waiting for it. */
const ABANDONED_MS = 250;

let worker: Worker | undefined;
let queue: Promise<unknown> = Promise.resolve();

/**
 * Formats a note in a worker, which is ended and replaced if it gets stuck. Returns null if the
 * note could not be formatted. Code that was not coloured in time stays plain.
 */
export function formatInWorker(job: Job, signal?: AbortSignal): Promise<Formatted | null> {
  const result = queue.then(() => (signal?.aborted ? null : run(job, signal)));
  queue = result.catch(() => null);
  return result;
}

function run(job: Job, signal?: AbortSignal) {
  return new Promise<Formatted | null>((resolve) => {
    const active = (worker ??= new Worker(new URL("./note.worker.ts", import.meta.url), {
      type: "module",
    }));
    let note: Formatted | null = null;
    let timer: ReturnType<typeof setTimeout>;
    function finish() {
      clearTimeout(timer);
      signal?.removeEventListener("abort", abandon);
      active.onmessage = active.onerror = null;
      resolve(note);
    }
    function stop() {
      active.terminate();
      worker = undefined;
      finish();
    }
    function abandon() {
      clearTimeout(timer);
      timer = setTimeout(stop, ABANDONED_MS);
    }
    timer = setTimeout(stop, DEADLINE_MS);
    signal?.addEventListener("abort", abandon);
    active.onerror = stop;
    active.onmessage = ({ data }: MessageEvent<Reply>) => {
      if (data.kind === "note") note = data.note;
      else if (data.kind === "done") finish();
      else {
        const block = note?.blocks[data.block];
        if (block?.kind === "code") block.coloured = data.html;
      }
    };
    active.postMessage(job);
  });
}
