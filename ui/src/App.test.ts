import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import App from "./App.svelte";
import { all, library as lib } from "./lib/state.svelte";
import { commands } from "./lib/bindings";
import { newSource } from "./lib/catalog";

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ isMaximized: async () => false }),
}));

let component: Record<string, unknown>;
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  vi.spyOn(lib, "start").mockResolvedValue();
  vi.spyOn(lib, "refresh").mockResolvedValue(null);
  vi.spyOn(commands, "feed").mockResolvedValue({
    status: "ok",
    data: { rows: [], next: null, bound: { filter: all, ceiling: "0" }, total: 0, unread: 0 },
  });
  lib.filter = all;
  component = mount(App, { target: document.body });
  flushSync();
});
afterEach(async () => {
  lib.modal = null;
  lib.saving = 0;
  lib.filter = all;
  // Dialogs finish closing on a timer.
  await vi.runOnlyPendingTimersAsync();
  await unmount(component);
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const press = (init: KeyboardEventInit) => {
  const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return event;
};

it("keeps the space between two search words typed slowly", async () => {
  const input = document.querySelector<HTMLInputElement>(".search input")!;
  input.value = "memory ";
  input.dispatchEvent(new Event("input", { bubbles: true }));
  await vi.advanceTimersByTimeAsync(200);
  expect(lib.filter.search).toBe("memory");
  expect(input.value).toBe("memory ");
  lib.filter = all;
  await tick();
  expect(input.value).toBe("");
});

it("makes the title bar about the models while they are open", async () => {
  const at = "2026-12-27T11:00:00Z";
  const status = () => document.querySelector("header > small")?.textContent!.trim();
  const button = () => document.querySelector<HTMLButtonElement>("header > button.outline");
  const refreshModels = vi.spyOn(lib, "refreshModels").mockResolvedValue();
  const settings = (track_models: "on" | "off") =>
    ({ settings: { track_models, theme: "dark" }, dwell_ms: null, onboarding_complete: true }) as typeof lib.prefs;
  try {
    lib.now = Date.parse("2026-12-27T12:00:00Z");
    lib.filter = { ...all, source_id: "codex", search: "memory" };
    lib.tracker = {
      labs: [],
      rumours: [],
      released: [],
      rhythms: {},
      changes: [],
      watches: [],
      model_notifications: "off",
      rumour_check: { updated: "2026-12-27T11:30:00Z", error: null },
      released_check: { updated: at, error: null },
    };
    lib.prefs = settings("off");
    lib.showingModels = true;
    flushSync();
    expect([status(), button()]).toEqual([undefined, null]);

    lib.prefs = settings("on");
    flushSync();
    expect(status()).toBe("Checked 1 hr ago");
    button()!.click();
    expect(refreshModels).toHaveBeenCalledWith(true);
    expect(lib.refresh).not.toHaveBeenCalled();

    // The search belongs to the releases: it starts empty here, and goes back to all of them.
    const input = document.querySelector<HTMLInputElement>(".search input")!;
    expect(input.value).toBe("");
    input.value = "memory";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await vi.advanceTimersByTimeAsync(200);
    flushSync();
    expect(lib.showingModels).toBe(false);
    expect(lib.filter).toEqual({ ...all, search: "memory" });
    button()!.click();
    expect(lib.refresh).toHaveBeenCalledWith(all);
  } finally {
    lib.showingModels = false;
    lib.prefs = undefined;
    lib.tracker = undefined;
  }
});

it("opens links on a left or middle click only", () => {
  const open = vi.spyOn(lib, "open").mockReturnValue();
  const link = document.createElement("a");
  link.href = "https://example.org/";
  document.body.append(link);
  const click = (type: string, button: number) =>
    link.dispatchEvent(new MouseEvent(type, { button, bubbles: true, cancelable: true }));
  click("auxclick", 2);
  expect(open).not.toHaveBeenCalled();
  click("auxclick", 1);
  click("click", 0);
  expect(open).toHaveBeenCalledTimes(2);
});

it("confirms links in a Custom note until its Official text is on screen, and moves between notes", async () => {
  const at = "2026-12-19T12:00:00Z";
  const note = (official: boolean, hash: string, body: string) => ({
    id: "note",
    official,
    first_seen_at: at,
    read_at: at,
    release: {
      source_id: "codex",
      external_id: "note",
      version: null,
      channel: "stable" as const,
      title: "Note",
      published_at: at,
      published_at_estimated: false,
      published_time_known: true,
      fetched_at: at,
      url: "https://example.org/note",
      body_markdown: body,
      body_plain: body,
      content_hash: hash,
    },
    tidy: {
      title: "Note",
      sections: [],
      footer_markdown: body,
      credits_markdown: null,
      contributor_count: 0,
      partial_changes: null,
      has_changes: false,
    },
  });
  const load = vi.spyOn(commands, "getRelease").mockResolvedValue({
    status: "ok",
    data: note(false, "custom", "[Read more](https://custom.example/)"),
  });
  const openLink = vi.spyOn(lib, "openNoteLink").mockReturnValue();
  lib.catalog = {
    categories: [],
    sources: [{ ...newSource(), id: "codex", name: "Codex", official: true }],
  };
  const { release } = note(false, "custom", "");
  lib.feed.page = {
    rows: [
      {
        id: "note",
        source_id: release.source_id,
        external_id: release.external_id,
        version: null,
        channel: release.channel,
        title: "Note",
        display_title: "Note",
        published_at: at,
        published_at_estimated: false,
        published_time_known: true,
        official: false,
        first_seen_at: at,
        fetched_at: at,
        read_at: at,
        excerpt: "",
      },
    ],
    next: null,
    bound: { filter: all, ceiling: "1" },
    total: 1,
    unread: 0,
  };
  lib.feed.page.rows.push({ ...lib.feed.page.rows[0], id: "last" });
  lib.feed.select("note");
  const click = (link = "a") =>
    document
      .querySelector(`article .prose ${link}`)!
      .dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  try {
    await vi.advanceTimersByTimeAsync(50);
    let reply!: () => void;
    load.mockReturnValue(
      new Promise((resolve) => {
        reply = () =>
          resolve({
            status: "ok",
            data: note(true, "official", "[Read more](https://official.example/) ![github.com](https://img.example/a.png)"),
          });
      }),
    );
    Object.assign(lib.feed.rows[0], { official: true, fetched_at: "2026-12-19T13:00:00Z" });
    await vi.advanceTimersByTimeAsync(50);
    click();
    expect(openLink).toHaveBeenLastCalledWith("https://custom.example/", false, "Read more");
    reply();
    await vi.advanceTimersByTimeAsync(50);
    click();
    expect(openLink).toHaveBeenLastCalledWith("https://official.example/", true, "Read more");
    // Only the description is checked against the address, not the website shown beside it.
    click("a.media svg");
    expect(openLink).toHaveBeenLastCalledWith("https://img.example/a.png", true, "github.com");
    // Moving past either end stays on the last or first note.
    for (const [key, id] of [["j", "last"], ["ArrowDown", "last"], ["k", "note"], ["ArrowUp", "note"]]) {
      press({ key });
      await vi.advanceTimersByTimeAsync(50);
      expect(lib.feed.selected).toBe(id);
    }
  } finally {
    lib.feed.select(undefined);
    lib.feed.page = undefined;
    lib.catalog = { categories: [], sources: [] };
  }
});

it("refreshes instead of reloading, and never reloads behind a dialog", async () => {
  expect(press({ key: "F5" }).defaultPrevented).toBe(true);
  expect(lib.refresh).toHaveBeenCalledOnce();
  lib.modal = "settings";
  await tick();
  expect(press({ key: "r", ctrlKey: true }).defaultPrevented).toBe(true);
  expect(lib.refresh).toHaveBeenCalledOnce();
});

it("keeps Settings open while a save is waiting", async () => {
  lib.modal = "settings";
  lib.saving = 1;
  await vi.advanceTimersByTimeAsync(50);
  const dialog = () => document.querySelector(".dialog.settings[data-state=open]");
  expect(dialog()).toBeTruthy();
  press({ key: "Escape" });
  await vi.advanceTimersByTimeAsync(50);
  expect(dialog()).toBeTruthy();
  expect(lib.modal).toBe("settings");
  lib.saving = 0;
  press({ key: "Escape" });
  await vi.advanceTimersByTimeAsync(50);
  expect(dialog()).toBeNull();
  expect(lib.modal).toBeNull();
});

describe("styles", () => {
  const style = document.createElement("style");
  beforeEach(() => {
    style.textContent = readFileSync("src/app.css", "utf8").replace(/^@import .*$/m, "");
    document.head.append(style);
  });
  afterEach(() => style.remove());
  const look = (selector: string) => getComputedStyle(document.querySelector(selector)!);

  it("sets a dialog's title apart from its text", async () => {
    lib.pendingLink = {
      confirm: true,
      domain: "example.org",
      reason: "custom",
      shownDomain: null,
      href: "https://example.org/",
    };
    await vi.advanceTimersByTimeAsync(50);
    expect(look(".confirm [role=heading]").fontSize).toBe("18px");
    expect(look(".confirm [data-dialog-description]").marginBottom).toBe("18px");
    lib.pendingLink = null;
    lib.modal = "palette";
    await vi.advanceTimersByTimeAsync(50);
    expect(look(".palette-footer").fontSize).toBe("12px");
  });

  it("shows when Unread only is on", () => {
    const button = "[aria-label='Unread only']";
    const off = look(button).color;
    lib.filter = { ...all, unread_only: true };
    flushSync();
    expect(look(button).color).not.toBe(off);
  });
});
