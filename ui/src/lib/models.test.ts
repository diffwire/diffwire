import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import Models from "./Models.svelte";
import {
  byMonth,
  olderTimestamp,
  price,
  tokens,
  type ReleasedModel,
} from "./models";
import { library as lib } from "./state.svelte";
import type { ModelTracker_Serialize as ModelTracker, Settings_Serialize as Settings } from "./bindings";

const model = (change: Partial<ReleasedModel> = {}): ReleasedModel => ({
  lab: "acme",
  name: "Acme 2",
  released: "2026-12-21",
  context: 1048576,
  input_price: 2.5,
  output_price: 10,
  open_weights: false,
  preview: false,
  retired: false,
  ...change,
});
const at = "2026-12-27T11:00:00Z";
const tracker = (): ModelTracker => ({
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
  released: [model(), model({ lab: "orbit", name: "Orbit 5", released: "2026-11-30", preview: true })],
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
    },
  };
  component = mount(Models, { target: document.body });
  flushSync();
  return () => document.body.textContent!.replace(/\s+/g, " ");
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
  const text = open();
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
  expect(text()).toContain("Checked 1 hr ago");
});

it("lists releases with their date, and only the chosen lab's", () => {
  open();
  const rows = () =>
    [...document.querySelectorAll(".released li")].map((row) => row.textContent!.replace(/\s+/g, " ").trim());
  expect(rows()[0]).toMatch(/^21 Dec .*Acme 2 Acme .*1M context.*\$2\.50 in · \$10 out/);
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
  const select = document.querySelector("select")!;
  expect([...select.options].map((option) => option.text)).toEqual(["All labs", "Acme", "Orbit"]);
  select.value = "orbit";
  select.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
  expect(rows()).toHaveLength(1);
  expect(document.querySelector(".rumour-head")).toBeNull();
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

it("groups by month and shortens numbers", () => {
  const months = byMonth([model(), model({ released: "2026-12-01" }), model({ released: "2025-12-31" })]);
  expect(months.map(({ label, models }) => [label, models.length])).toEqual([
    ["December 2026", 2],
    ["December 2025", 1],
  ]);
  expect([1048576, 1050000, 262144, 128000, 512, null].map(tokens)).toEqual(["1M", "1.05M", "256K", "128K", "512", null]);
  expect(price(model({ input_price: 0.075, output_price: 0.3 }))).toBe("$0.075 in · $0.30 out");
  expect(price(model({ input_price: 0, output_price: 0 }))).toBe("Free");
  expect(price(model({ output_price: null }))).toBeNull();
  expect(
    olderTimestamp("2026-12-27T11:00:00.5Z", "2026-12-27T11:00:00Z"),
  ).toBe("2026-12-27T11:00:00Z");
});

it("handles a rumour from a lab not yet in the bundled list", () => {
  const base = tracker();
  lib.tracker = {
    ...base,
    rumours: [{ ...base.rumours[0], id: "nova-1", lab: "nova", name: "Nova 1" }],
  };
  const text = open();
  expect(text()).toContain("Nova 1");
  expect(document.querySelector(".rumour-head small")!.textContent).toBe("nova");
  expect(document.querySelector(".rumour-head .tile")!.textContent!.trim()).toBe("N");
  const select = document.querySelector("select")!;
  expect([...select.options].map((option) => option.value)).toContain("nova");
});
