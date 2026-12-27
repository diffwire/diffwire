import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import Models from "./Models.svelte";
import {
  byMonth,
  detail,
  olderTimestamp,
  releaseDays,
  rhythm,
  storyEvents,
  utcDay,
  type Change,
  type ReleasedModel,
} from "./models";
import { commands } from "./bindings";
import { library as lib } from "./state.svelte";
import type { ModelTracker_Serialize as ModelTracker, Settings_Serialize as Settings } from "./bindings";

const model = (change: Partial<ReleasedModel> = {}): ReleasedModel => ({
  lab: "acme",
  name: "Acme 2",
  key: "acme 2",
  stories: [],
  released: "2026-12-21",
  open_weights: false,
  preview: false,
  retired: false,
  ...change,
});
const at = "2026-12-27T11:00:00Z";
const tracker = (): ModelTracker => ({
  rhythms: {},
  changes: [],
  watches: [],
  model_notifications: "off",
  labs: [
    { id: "acme", name: "Acme", owner: null },
    { id: "orbit", name: "Orbit", owner: null },
    { id: "quiet", name: "Quiet", owner: null },
  ],
  rumours: [
    {
      id: "acme-3",
      lab: "acme",
      name: "Acme 3",
      key: "acme 3",
      released_as: null,
      summary: "The next one.",
      expected: { text: "Next week", who: "Jo", by: "2026-12-20" },
      checked: "2026-12-26",
      evidence: [
        { kind: "official", who: "Jo", text: "“Next week.”", date: "2026-12-13", url: "https://www.example.org/post" },
        { kind: "denial", who: "Sam", text: "Not yet.", date: "2026-12-14", url: "https://example.com/" },
      ],
      rating: "confirmed",
      overdue: true,
      stale: false,
    },
  ],
  released: [model(), model({ lab: "orbit", name: "Orbit 5", key: "orbit 5", released: "2026-11-30", preview: true })],
  rumour_check: { updated: at, error: null },
  released_check: { updated: at, error: null },
});

let component: Record<string, unknown> | undefined;
function open(track: Settings["track_models"] = "on") {
  lib.prefs = {
    dwell_ms: null,
    onboarding_complete: true,
    settings: {
      single_keys: "enabled",
      poll_interval_minutes: "15",
      mark_read_mode: "manual",
      theme: "dark",
      show_prereleases: "off",
      update_checks: "automatic",
      tidy_notes: "on",
      track_models: track,
      model_notifications: "off",
    },
  };
  component = mount(Models, { target: document.body });
  flushSync();
  return () => document.body.textContent!.replace(/\s+/g, " ");
}
const options = () => [...document.querySelectorAll<HTMLElement>('[role="option"]')];
/** Opens the lab menu and says what it offers. */
async function labs() {
  const trigger = document.querySelector<HTMLElement>(".select")!;
  trigger.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
  await vi.waitFor(() => expect(options()).not.toHaveLength(0));
  return options().map((option) => option.textContent!.trim());
}
async function choose(name: string) {
  const option = options().find((item) => item.textContent!.trim() === name)!;
  option.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, cancelable: true }));
  await vi.waitFor(() => expect(options()).toHaveLength(0));
}
beforeEach(() => {
  lib.now = Date.parse("2026-12-27T12:00:00Z");
  lib.tracker = tracker();
});
afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  lib.tracker = undefined;
  lib.prefs = undefined;
  vi.restoreAllMocks();
});

it("says what it will contact before it is turned on", () => {
  const save = vi.spyOn(lib, "save").mockReturnValue();
  const text = open("off");
  expect(text()).toContain("models.dev");
  expect(text()).toContain("GitHub");
  expect(text()).not.toContain("Acme 3");
  document.querySelector<HTMLButtonElement>(".models-intro button")!.click();
  expect(save).toHaveBeenCalledWith({ track_models: "on" });
});

it("shows how solid a rumour is in words as well, with its evidence", () => {
  open();
  const rumour = document.querySelector(".rumours > li")!;
  expect(rumour.querySelectorAll(".meter .filled")).toHaveLength(4);
  expect(rumour.textContent).toContain("Confirmed");
  expect(rumour.textContent!.replace(/\s+/g, " ")).toContain("4 of 4");
  expect(rumour.textContent).toContain("Overdue");
  expect(rumour.textContent).toContain("Denied");
  const link = rumour.querySelector("a")!;
  expect([link.href, link.textContent, link.title]).toEqual([
    "https://www.example.org/post",
    "example.org",
    "https://www.example.org/post",
  ]);
  expect(rumour.querySelector("time")!.title).toBe("13 Dec 2026");
});

it("lists releases with their date, and only the chosen lab's", async () => {
  open();
  const rows = () =>
    [...document.querySelectorAll(".released li")].map((row) => row.textContent!.replace(/\s+/g, " ").trim());
  expect(rows()[0]).toMatch(/^21 Dec .*Acme 2 Acme/);
  expect(rows()[1]).toContain("Preview");
  const show = (name: string) => {
    [...document.querySelectorAll<HTMLButtonElement>(".views button")].find((button) => button.textContent!.trim() === name)!.click();
    flushSync();
  };
  show("Rumoured");
  expect([rows().length, document.querySelectorAll(".rumour-head").length]).toEqual([0, 1]);
  show("Released");
  expect([rows().length, document.querySelectorAll(".rumour-head").length]).toEqual([2, 0]);
  show("All");
  expect(await labs()).toEqual(["All labs", "Acme", "Orbit"]);
  await choose("Orbit");
  expect(rows()).toHaveLength(1);
  expect(document.querySelector(".rumour-head")).toBeNull();
  expect(document.querySelector(".select")!.textContent!.trim()).toBe("Orbit");
  await labs();
  await choose("All labs");
  expect(rows()).toHaveLength(2);
});

it("tells a missing list from an empty one", () => {
  lib.tracker = {
    ...tracker(),
    rumours: [],
    rumour_check: { updated: null, error: "offline" },
    released_check: { updated: at, error: "unexpected HTTP 500" },
  };
  const text = open();
  expect(text()).toContain("Couldn’t get the rumours: offline");
  expect(text()).not.toContain("No rumours");
  expect(text()).toContain("Couldn’t update the released models: unexpected HTTP 500. Showing the list from 27 Dec 2026");
  expect(text()).toContain("Acme 2");
  lib.tracker = { ...lib.tracker, rumour_check: { updated: at, error: null } };
  flushSync();
  expect(text()).toContain("No rumours right now");
});

it("groups by month and picks the older check", () => {
  const months = byMonth([model(), model({ released: "2026-12-01" }), model({ released: "2025-12-31" })]);
  expect(months.map(({ label, models }) => [label, models.length])).toEqual([
    ["December 2026", 2],
    ["December 2025", 1],
  ]);
  expect(
    olderTimestamp("2026-12-27T11:00:00.5Z", "2026-12-27T11:00:00Z"),
  ).toBe("2026-12-27T11:00:00Z");
});

it("handles a rumour from a lab not yet in the bundled list", async () => {
  const base = tracker();
  lib.tracker = {
    ...base,
    rumours: [{ ...base.rumours[0], id: "nova-1", lab: "nova", name: "Nova 1" }],
  };
  const text = open();
  expect(text()).toContain("Nova 1");
  expect(document.querySelector(".rumour-head small")!.textContent).toBe("nova");
  expect(document.querySelector(".rumour-head .tile")!.textContent!.trim()).toBe("N");
  expect(await labs()).toContain("nova");
});

const change = (id: number, name: string, what: object = { kind: "new_rumour" }): Change =>
  ({
    id: String(id),
    at,
    lab: name.split(" ")[0].toLowerCase(),
    key: name.toLowerCase(),
    name,
    seen: false,
    ...what,
  }) as Change;
/** Stands in for the saved tracker. */
function backend(state: ModelTracker) {
  lib.tracker = state;
  const done = async <T>(data: T) => ({ status: "ok" as const, data });
  const reply = (edit: () => void) => {
    edit();
    return done(null);
  };
  vi.spyOn(commands, "modelTracker").mockImplementation(() => done(structuredClone(state)));
  return {
    all: vi.spyOn(commands, "markAllModelChangesSeen").mockImplementation((through) =>
      reply(() => state.changes.forEach((item) => (item.seen ||= +item.id <= +through)))),
    one: vi.spyOn(commands, "markModelChangesSeen").mockImplementation((lab, key, through) =>
      reply(() =>
        state.changes.forEach((item) => {
          if (item.lab === lab && item.key === key && +item.id <= +through) item.seen = true;
        }))),
    watch: vi.spyOn(commands, "setModelWatch").mockImplementation(({ lab, key }, on) =>
      reply(() => {
        state.watches = state.watches.filter((item) => item.lab !== lab || item.key !== key);
        if (on) state.watches.push({ lab, key: key ?? null });
      })),
  };
}
const button = (name: string | RegExp, within: ParentNode = document) => {
  const found = [...within.querySelectorAll("button")].find((item) => {
    const label = item.textContent!.replace(/\s+/g, " ").trim();
    return typeof name === "string" ? label === name : name.test(label);
  });
  if (!found) throw new Error(`No button ${name}`);
  return found;
};
const name = (text: string, prefix = "list") =>
  [...document.querySelectorAll<HTMLButtonElement>(`.model-name[id^="${prefix}-"]`)].find(
    (item) => item.textContent === text,
  )!;
const scroller = () => document.querySelector<HTMLElement>(".models .scroll")!;
const heading = () => document.querySelector("h1")?.textContent;
const press = (key: string, init: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  document.activeElement!.dispatchEvent(event);
  flushSync();
  return event;
};

it("says nothing about changes until there are some", () => {
  lib.tracker = { ...tracker(), changes: [{ ...change(1, "Acme 3"), seen: true }] };
  open();
  expect(document.querySelector(".since,.model-dot")).toBeNull();
});

it("marks only what is in view as seen, up to the newest change shown", async () => {
  const saved = backend({
    ...tracker(),
    changes: [change(9, "Orbit 5", { kind: "released", rumour_ids: [] }), change(4, "Acme 3")],
  });
  open();
  expect(document.querySelector(".tally small")!.textContent).toBe("1 new rumour · 1 release");
  expect(document.querySelectorAll(".model-dot")).toHaveLength(2);
  button("Rumoured").click();
  flushSync();
  expect(document.querySelector(".tally small")!.textContent).toBe("1 new rumour");
  button("Mark seen").click();
  await vi.waitFor(() => expect(document.querySelector(".since")).toBeNull());
  expect(saved.one.mock.calls).toEqual([["acme", "acme 3", "9"]]);
  button("All").click();
  flushSync();
  button("Mark seen").click();
  await vi.waitFor(() => expect(document.querySelector(".since,.model-dot")).toBeNull());
  expect(saved.all).toHaveBeenCalledWith("9");
});

it("opens a story, clears its dot and goes back to the same place", async () => {
  const saved = backend({ ...tracker(), changes: [change(2, "Acme 3"), change(1, "Orbit 5")] });
  open();
  scroller().scrollTop = 120;
  const id = name("Acme 3").id;
  name("Acme 3").click();
  await vi.waitFor(() => expect(document.activeElement!.id).toBe("models-back"));
  expect([heading(), scroller().scrollTop]).toEqual(["Acme 3", 0]);
  expect([...document.querySelectorAll(".story-log strong:first-child")].map((item) => item.textContent)).toEqual([
    "First confirmation", "Jo", "Denied", "Sam",
  ]);
  await vi.waitFor(() => expect(lib.modelIndex.unseen.map((item) => item.name)).toEqual(["Orbit 5"]));
  expect(saved.one.mock.calls).toEqual([["acme", "acme 3", "2"]]);

  // From one story to the next, and back through both.
  name("Acme 2").click();
  await vi.waitFor(() => expect(heading()).toBe("Acme 2"));
  expect(button(/^Back/).textContent!.trim()).toBe("Back to Acme 3");
  expect(press("ArrowLeft", { altKey: true }).defaultPrevented).toBe(true);
  await vi.waitFor(() => expect(heading()).toBe("Acme 3"));
  press("Escape");
  await vi.waitFor(() => expect(document.activeElement!.id).toBe(id));
  expect([heading(), scroller().scrollTop]).toEqual([undefined, 120]);
});

it("keeps Escape for whatever is in front of a story", async () => {
  backend(tracker());
  open();
  name("Acme 3").click();
  await vi.waitFor(() => expect(heading()).toBe("Acme 3"));
  lib.modal = "settings";
  press("Escape");
  expect(heading()).toBe("Acme 3");
  lib.modal = null;
});

it("follows an open rumour into its release, and closes when the model is gone", async () => {
  const state = tracker();
  backend(state);
  const text = open();
  name("Acme 3").click();
  await vi.waitFor(() => expect(heading()).toBe("Acme 3"));
  const [rumour] = state.rumours;
  lib.tracker = {
    ...state,
    rumours: [],
    released: [
      model({
        name: "Acme Pro",
        key: "acme pro",
        released: "2026-12-22",
        stories: [{ ...rumour, days_to_release: 9 }],
      }),
    ],
  };
  flushSync();
  expect(heading()).toBe("Acme Pro");
  expect(text()).toContain("First reported 9 days before release.");
  expect(text()).toContain("Rumoured as “Acme 3”");
  expect(document.querySelector(".story-log li:last-child strong")!.textContent).toBe("Released");
  lib.tracker = { ...state, rumours: [], released: [] };
  flushSync();
  await vi.waitFor(() => expect(heading()).toBeUndefined());
  expect(text()).toContain("No rumours right now");
});

it("gives a release without rumours a story of its own", async () => {
  backend({ ...tracker(), rhythms: { orbit: { last_release: "2026-11-30", gaps: null } } });
  const text = open();
  name("Orbit 5").click();
  await vi.waitFor(() => expect(heading()).toBe("Orbit 5"));
  expect(text()).toContain("Release details");
  expect(text()).not.toMatch(/First reported|Before release/);
  expect(text()).toContain("Last release 27 days ago.");
  button("All Orbit models").click();
  await vi.waitFor(() => expect(heading()).toBeUndefined());
  expect(document.querySelector(".select")!.textContent!.trim()).toBe("Orbit");
});

it("offers Watching only while something is watched", async () => {
  const saved = backend(tracker());
  open();
  expect(() => button("Watching")).toThrow();
  const bell = () => document.querySelector<HTMLButtonElement>(".rumours .row-bell")!;
  bell().click();
  await vi.waitFor(() => expect(bell().ariaPressed ?? bell().getAttribute("aria-pressed")).toBe("true"));
  expect(saved.watch).toHaveBeenCalledWith({ lab: "acme", key: "acme 3" }, true);
  button("Watching").click();
  flushSync();
  expect(document.querySelectorAll(".rumour-head,.released li")).toHaveLength(1);
  bell().click();
  await vi.waitFor(() => expect(() => button("Watching")).toThrow());
  expect(document.querySelector('.views [aria-pressed="true"]')!.textContent!.trim()).toBe("All");
  // Watching a lab covers all its models.
  lib.tracker = { ...tracker(), watches: [{ lab: "acme", key: null }] };
  flushSync();
  button("Watching").click();
  flushSync();
  expect(document.querySelectorAll(".rumour-head,.released li")).toHaveLength(2);
});

it("puts releases on the timeline, but not rumours, and remembers when it is closed", () => {
  localStorage.clear();
  lib.tracker = {
    ...tracker(),
    released: [model(), model({ name: "Acme Mini", key: "acme mini" }), model({ name: "Old", key: "old", released: "2026-11-29" })],
  };
  open();
  expect(document.querySelector(".timeline-toggle small")!.textContent!.trim()).toBe("2 releases in the last 4 weeks");
  const pins = [...document.querySelectorAll(".pin")];
  expect(pins.map((pin) => pin.getAttribute("aria-label"))).toEqual(["21 Dec: Acme 2, Acme Mini"]);
  expect(document.querySelector(".stated")!.textContent).toContain("Next week · Jo");
  document.querySelector<HTMLButtonElement>(".timeline-toggle")!.click();
  flushSync();
  expect(document.querySelector(".axis,.stated")).toBeNull();
  expect(localStorage.getItem("diffwire.model-timeline")).toBe("closed");
  localStorage.clear();
});

it("words release gaps, days and changes plainly", () => {
  const today = utcDay(Date.parse("2026-12-27T12:00:00Z"));
  const last = (last_release: string, gaps: object | null = null) =>
    rhythm({ last_release, gaps } as ModelTracker["rhythms"][string], today);
  expect(last("2026-12-27")).toBe("Last release today.");
  expect(last("2026-12-26")).toBe("Last release yesterday.");
  expect(last("2026-12-21", { count: 14, low: 14, high: 42 })).toBe(
    "Last release 6 days ago. Gaps are usually 14 to 42 days.",
  );
  const days = releaseDays([model({ released: "2026-11-30" }), model({ released: "2026-12-28" })], today);
  expect([days.length, days[0].date, days[0].releases.length, days[27].date]).toEqual([28, "2026-11-30", 1, "2026-12-27"]);
  const timing = (to: object | null) =>
    detail(change(1, "Acme 3", { kind: "timing_changed", from: { text: "Soon", who: "Jo", by: null }, to }));
  expect(timing({ text: "In March", who: "Jo", by: null })).toBe("Timing changed. Now “In March”, was “Soon”");
  expect(timing({ text: "Soon", who: "Sam", by: null })).toBe(
    "Timing changed. Now “Soon” according to Sam, was “Soon” according to Jo",
  );
  expect(timing(null)).toBe("Timing changed. Now no date given, was “Soon”");
});

it("only says that the timing changed when a change was recorded", () => {
  const { evidence } = tracker().rumours[0];
  const statements = [evidence[0], { ...evidence[0], url: "https://example.org/2", date: "2026-12-20" }];
  expect(storyEvents(statements, []).map((item) => item.title)).toEqual(["First confirmation", "Statement"]);
  const recorded = change(1, "Acme 3", { kind: "timing_changed", from: null, to: null });
  expect(storyEvents(statements, [recorded]).at(-1)!.title).toBe("Timing changed");
});
