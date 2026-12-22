import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { InProcessWorker } from "../test-worker";
import { render } from "./markdown";
import type { Job } from "./note-format";
import { DEADLINE_MS } from "./note-worker";

const stuck = "```rust\na(a(a(\n```";
/** The first test starts the first worker. Later ones reuse whichever is still running. */
const started: TestWorker[] = [];

/** Never answers a note holding `stuck`, or only formats it when `colours` is what hangs. */
class TestWorker extends InProcessWorker {
  static colours = false;
  terminated = false;

  constructor() {
    super();
    started.push(this);
  }

  postMessage(job: Job) {
    if (!job.pieces.some(({ markdown }) => markdown.includes(stuck))) return super.postMessage(job);
    if (!TestWorker.colours) return;
    super.postMessage({ ...job, colour: false });
    const deliver = this.onmessage!;
    this.onmessage = (event) => {
      if (event.data.kind !== "done") deliver(event);
    };
  }

  terminate() {
    this.terminated = true;
    super.terminate();
  }
}

beforeEach(() => {
  TestWorker.colours = false;
  vi.stubGlobal("Worker", TestWorker);
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("ends a stuck worker, shows plain text and formats the next note in a new one", async () => {
  const hostile = render(`<b>x</b>\n\n${stuck}`);
  const next = render("**fine**");
  await vi.advanceTimersByTimeAsync(DEADLINE_MS);
  const shown = await hostile;
  expect(shown.querySelector(".plain-notice")).toBeTruthy();
  expect(shown.querySelector("b, pre")).toBeNull();
  expect(shown.querySelector(".plain-text")?.textContent).toBe(`<b>x</b>\n\n${stuck}`);
  expect((await next).querySelector("strong")?.textContent).toBe("fine");
  expect(started.map((worker) => worker.terminated)).toEqual([true, false]);
});

it("keeps the formatting when only colouring the code gets stuck", async () => {
  TestWorker.colours = true;
  const hostile = render(`**Before**\n\n${stuck}`);
  await vi.advanceTimersByTimeAsync(DEADLINE_MS);
  const shown = await hostile;
  expect(shown.querySelector("strong")?.textContent).toBe("Before");
  expect(shown.querySelector(".fence pre")?.textContent).toBe("a(a(a(");
  expect(shown.querySelector(".fence button")?.textContent).toBe("Copy");
  expect(shown.querySelector(".plain-notice")).toBeNull();
  expect(started.at(-1)?.terminated).toBe(true);
});

it("does not keep the next note waiting for one that was left", async () => {
  const before = started.length;
  const left = new AbortController();
  void render(stuck, left.signal);
  await vi.advanceTimersByTimeAsync(0);
  const skipped = new AbortController();
  void render(`${stuck} again`, skipped.signal);
  const next = render("**fine**");
  left.abort();
  skipped.abort();
  await vi.advanceTimersByTimeAsync(DEADLINE_MS / 10);
  expect((await next).querySelector("strong")).toBeTruthy();
  expect(started.slice(before).map((worker) => worker.terminated)).toEqual([true, false]);
});

it("shows plain text when the worker fails", async () => {
  const shown = render(stuck);
  await vi.advanceTimersByTimeAsync(0);
  started.at(-1)!.onerror!();
  expect((await shown).querySelector(".plain-notice")).toBeTruthy();
});
