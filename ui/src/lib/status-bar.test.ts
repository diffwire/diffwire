import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import StatusBar from "./StatusBar.svelte";
import { all, library } from "./state.svelte";
import { commands, type Source_Serialize as Source } from "./bindings";

function makeSource(id: string, name: string, followed = true): Source {
  return {
    id,
    name,
    vendor: "Vendor",
    official: true,
    official_web_url: "https://example.org",
    followed,
    categories: [],
    adapter: "rss_atom",
    url: "https://example.org/feed",
    repo: null,
    selectors: null,
    product_filter: null,
    refresh_minutes: null,
  };
}

let prevCatalog = library.catalog;
let prevHealth = library.health;
let prevPrefs = library.prefs;
let prevNow = library.now;
let prevPage = library.feed.page;
let prevModal = library.modal;
let prevTab = library.tab;

beforeEach(() => {
  vi.useFakeTimers();
  prevCatalog = library.catalog;
  prevHealth = library.health;
  prevPrefs = library.prefs;
  prevNow = library.now;
  prevPage = library.feed.page;
  prevModal = library.modal;
  prevTab = library.tab;
  library.notify("");
  library.error = "";
  library.manualRefresh = false;
  library.modal = null;
  library.tab = "general";
  library.now = Date.parse("2026-12-19T12:00:00Z");
  library.catalog = { categories: [], sources: [] };
  library.health = { checked: null, next_check: null, sources: [], targets: [] };
  library.prefs = {
    dwell_ms: 1500,
    onboarding_complete: true,
    settings: {
      single_keys: "enabled",
      poll_interval_minutes: "15",
      mark_read_mode: "dwell_1500ms",
      theme: "dark",
      show_prereleases: "off",
      update_checks: "automatic",
      tidy_notes: "on",
    },
  };
  library.feed.page = {
    rows: [],
    next: null,
    bound: { filter: all, ceiling: "312" },
    total: 312,
    unread: 148,
  };
});

afterEach(() => {
  library.notify("");
  library.error = "";
  library.manualRefresh = false;
  library.catalog = prevCatalog;
  library.health = prevHealth;
  library.prefs = prevPrefs;
  library.now = prevNow;
  library.feed.page = prevPage;
  library.modal = prevModal;
  library.tab = prevTab;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function renderBar() {
  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(StatusBar, { target });
  flushSync();
  return {
    footer: target.querySelector("footer")!,
    destroy: () => {
      unmount(component);
      target.remove();
    },
  };
}

it("shows polite confirmations for 4 seconds and keeps errors until dismissed", () => {
  const view = renderBar();
  try {
    const status = view.footer.querySelector('[role="status"]')!;
    expect(status.getAttribute("aria-live")).toBe("polite");

    library.notify("Marked 312 releases as read");
    flushSync();
    expect(status.textContent?.trim()).toBe("Marked 312 releases as read");

    vi.advanceTimersByTime(3999);
    flushSync();
    expect(status.textContent?.trim()).toBe("Marked 312 releases as read");

    vi.advanceTimersByTime(1);
    flushSync();
    expect(status.textContent?.trim()).toBe("");

    // A new confirmation resets the 4-second timer.
    library.notify("Source saved");
    vi.advanceTimersByTime(2500);
    library.notify("Catalog exported");
    vi.advanceTimersByTime(2500);
    flushSync();
    expect(status.textContent?.trim()).toBe("Catalog exported");
    vi.advanceTimersByTime(1500);
    flushSync();
    expect(status.textContent?.trim()).toBe("");

    // Errors stay until explicitly dismissed.
    library.report(new Error("Could not finish checking."));
    flushSync();
    const alert = view.footer.querySelector('[role="alert"]')!;
    expect(alert.textContent).toContain("Could not finish checking.");
    vi.advanceTimersByTime(10000);
    flushSync();
    expect(view.footer.querySelector('[role="alert"]')?.textContent).toContain(
      "Could not finish checking.",
    );
    alert.querySelector("button")!.click();
    flushSync();
    expect(view.footer.querySelector('[role="alert"]')).toBeNull();
  } finally {
    view.destroy();
  }
});

it("announces manual refresh counts and stays quiet for background polls", () => {
  vi.spyOn(commands, "syncStates").mockResolvedValue({
    status: "ok",
    data: { checked: null, next_check: null, sources: [], targets: [] },
  });
  vi.spyOn(commands, "feed").mockResolvedValue({
    status: "ok",
    data: { rows: [], next: null, bound: { filter: all, ceiling: "0" }, total: 0, unread: 0 },
  });

  // Manual refresh with 3 new releases.
  library.manualRefresh = true;
  library.update({ phase: "started", source_ids: ["a", "b"] });
  library.update({
    phase: "checked",
    source_id: "a",
    status: "ok",
    new_count: 2,
    error: null,
  });
  library.update({
    phase: "checked",
    source_id: "b",
    status: "ok",
    new_count: 1,
    error: null,
  });
  library.update({ phase: "completed", error: null });
  expect(library.notice).toBe("3 new releases");

  // Manual refresh with no new releases.
  library.manualRefresh = true;
  library.update({ phase: "started", source_ids: ["a"] });
  library.update({
    phase: "checked",
    source_id: "a",
    status: "ok",
    new_count: 0,
    error: null,
  });
  library.update({ phase: "completed", error: null });
  expect(library.notice).toBe("Up to date");

  // Manual refresh of a GitHub source that was just checked.
  library.manualRefresh = true;
  library.update({ phase: "started", source_ids: [] });
  library.update({ phase: "recently_checked", source_id: "a" });
  library.update({ phase: "completed", error: null });
  expect(library.notice).toBe("Checked less than 5 minutes ago");

  // Other sources were checked, so the result is about those.
  library.manualRefresh = true;
  library.update({ phase: "started", source_ids: ["b"] });
  library.update({ phase: "recently_checked", source_id: "a" });
  library.update({
    phase: "checked",
    source_id: "b",
    status: "ok",
    new_count: 0,
    error: null,
  });
  library.update({ phase: "completed", error: null });
  expect(library.notice).toBe("Up to date");

  // Background poll stays quiet.
  library.notify("");
  library.manualRefresh = false;
  library.update({ phase: "started", source_ids: ["a"] });
  library.update({
    phase: "checked",
    source_id: "a",
    status: "ok",
    new_count: 4,
    error: null,
  });
  library.update({ phase: "completed", error: null });
  expect(library.notice).toBe("");
});

it("renders right-side health, next check, uncapped counts, and shortcuts button in order", () => {
  const showSpy = vi.spyOn(library, "show").mockResolvedValue(undefined);
  library.catalog = {
    categories: [],
    sources: [
      makeSource("healthy", "Healthy", true),
      makeSource("broken-1", "Alpha", true),
      makeSource("broken-2", "Beta", true),
      makeSource("muted", "Unfollowed", false),
    ],
  };
  library.health = {
    checked: "2026-12-19T11:58:00Z",
    next_check: "2026-12-19T12:12:00Z",
    targets: [],
    sources: [
      {
        source_id: "healthy",
        last_checked_at: "2026-12-19T11:58:00Z",
        last_success_at: "2026-12-19T11:58:00Z",
        last_status: "ok",
        last_error: null,
      },
      {
        source_id: "broken-1",
        last_checked_at: "2026-12-19T11:58:00Z",
        last_success_at: null,
        last_status: "offline",
        last_error: "offline",
      },
      {
        source_id: "muted",
        last_checked_at: "2026-12-19T11:58:00Z",
        last_success_at: null,
        last_status: "offline",
        last_error: "ignored unfollowed error",
      },
    ],
  };

  const view = renderBar();
  try {
    // Does not repeat top-bar refresh/checked text.
    expect(view.footer.textContent).not.toContain("Checked ");
    expect(view.footer.textContent).not.toContain("Checking");

    // Exact right-side order: (1) source health, (2) next check, (3) exact counts, (4) ? button.
    const rightChildren = Array.from(
      view.footer.querySelector(".footer-right")!.children,
    ).map((el) => el.textContent?.trim());
    expect(rightChildren).toEqual([
      "1 source has a problem",
      "Next check in 12 min",
      "312 releases · 148 unread",
      "?",
    ]);

    // Clicking source health selects the first failing followed source.
    view.footer.querySelector<HTMLButtonElement>(".footer-problem")!.click();
    expect(showSpy).toHaveBeenCalledWith({ ...all, source_id: "broken-1" });

    // Plural wording when multiple followed sources fail.
    library.health = {
      ...library.health,
      sources: [
        ...library.health.sources,
        {
          source_id: "broken-2",
          last_checked_at: "2026-12-19T11:58:00Z",
          last_success_at: null,
          last_status: "blocked_by_host",
          last_error: "403",
        },
      ],
    };
    flushSync();
    expect(
      view.footer.querySelector(".footer-problem")?.textContent?.trim(),
    ).toBe("2 sources have problems");

    // Hides "Next check" when polling is Off.
    library.prefs = {
      ...library.prefs!,
      settings: { ...library.prefs!.settings, poll_interval_minutes: "off" },
    };
    flushSync();
    expect(view.footer.querySelector(".footer-next")).toBeNull();

    // Hides source health when all followed sources are healthy.
    library.health = {
      ...library.health,
      sources: library.health.sources.filter((s) => s.source_id === "muted"),
    };
    flushSync();
    expect(view.footer.querySelector(".footer-problem")).toBeNull();

    // Clicking "?" opens Settings > Keyboard shortcuts.
    view.footer.querySelector<HTMLButtonElement>(".footer-help")!.click();
    expect(library.modal).toBe("settings");
    expect(library.tab).toBe("shortcuts");
  } finally {
    view.destroy();
  }
});
