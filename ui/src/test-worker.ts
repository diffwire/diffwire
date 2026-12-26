/** jsdom has no workers: runs the note worker's code in the test's own thread. */
import { formatNote, type Job, type Reply } from "./lib/note-format";

export class InProcessWorker {
  onmessage: ((event: { data: Reply }) => void) | null = null;
  onerror: (() => void) | null = null;
  private ended = false;

  postMessage(job: Job) {
    void formatNote(structuredClone(job), (reply) => {
      if (!this.ended) this.onmessage?.({ data: structuredClone(reply) });
    });
  }

  terminate() {
    this.ended = true;
  }
}

globalThis.Worker = InProcessWorker as unknown as typeof Worker;

/** jsdom has no layout, so there is nothing to observe. */
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
