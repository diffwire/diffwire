import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { all, Feed, library, Progress } from "./state.svelte";
import {
  commands,
  type FeedSnapshot_Serialize as FeedSnapshot,
} from "./bindings";
function page(id: string, ceiling = "4", read_at: string | null = null): FeedSnapshot {
  const date = "2026-12-17T12:30:00Z";
  return {
    rows: [
      {
        id,
        source_id: "a",
        external_id: id,
        title: id,
        display_title: id,
        published_at: date,
        published_at_estimated: false,
        published_time_known: true,
        official: true,
        first_seen_at: date,
        fetched_at: date,
        read_at,
        excerpt: "",
        version: null,
        channel: "stable",
      },
    ],
    bound: { filter: { ...all, unread_only: true }, ceiling },
    next: { ceiling, id, published_at: date, backfill: false },
    total: 1,
    unread: read_at ? 0 : 1,
  };
}
afterEach(() => vi.restoreAllMocks());

it("appends pages under the view ceiling and keeps read rows only until navigation", async () => {
  const feed = new Feed();
  const first = page("4");
  vi.spyOn(commands, "feed")
    .mockResolvedValueOnce({ status: "ok", data: first })
    .mockResolvedValueOnce({ status: "ok", data: page("3") });
  await feed.load(first.bound.filter);
  await feed.load(first.bound.filter, true);
  expect(feed.rows.map((row) => row.id)).toEqual(["4", "3"]);
  expect(feed.page?.bound.ceiling).toBe("4");
  feed.rows[0].read_at = "now";
  feed.select("3");
  expect(feed.rows.map((row) => row.id)).toEqual(["3"]);
  expect(feed.current?.id).toBe("3");
});
it("deduplicates a row whose date was corrected between requests", async () => {
  const feed = new Feed();
  vi.spyOn(commands, "feed").mockResolvedValue({ status: "ok", data: page("4") });
  await feed.load(all);
  await feed.load(all, true);
  expect(feed.rows.map((row) => row.id)).toEqual(["4"]);
});
it("discards a late page after a scope change", async () => {
  const feed = new Feed();
  vi.spyOn(commands, "feed")
    .mockResolvedValueOnce({ status: "ok", data: page("1") })
    .mockResolvedValueOnce({ status: "ok", data: page("2") });
  await Promise.all([feed.load(all), feed.load({ ...all, source_id: "a" })]);
  expect(feed.selected).toBe("2");
});
it("tracks overlapping checks and clears failed spinners", () => {
  const progress = new Progress();
  progress.update({ phase: "started", source_ids: ["a", "b"] });
  progress.update({ phase: "checking", source_id: "a" });
  progress.update({ phase: "started", source_ids: [] });
  progress.update({ phase: "failed", source_id: "a", error: "offline" });
  expect(progress.total).toBe(2);
  expect(progress.pending).toEqual(["b"]);
  expect(progress.checking).toEqual([]);
});
it("counts unread releases across unloaded pages before confirming mark all", async () => {
  const loaded = { ...page("4", "99", "2026-12-17T12:31:00Z"), bound: { filter: all, ceiling: "99" } };
  vi.spyOn(commands, "feed").mockResolvedValue({ status: "ok", data: loaded });
  const countSpy = vi
    .spyOn(commands, "countUnread")
    .mockResolvedValue({ status: "ok", data: 312 });
  const markSpy = vi
    .spyOn(commands, "markAllRead")
    .mockResolvedValue({ status: "ok", data: null });
  library.filter = all;
  library.modal = null;
  await library.feed.load(all);
  await library.confirm();
  expect(countSpy).toHaveBeenCalledWith({ filter: all, ceiling: "99" });
  expect(library.markAllCount).toBe(312);
  expect(library.modal).toBe("markAll");
  await library.markAll();
  expect(markSpy).toHaveBeenCalledWith({ filter: all, ceiling: "99" });
  expect(library.feed.rows[0].read_at).toBeTruthy();
});
const ok = <T>(data: T) => ({ status: "ok" as const, data });
function snapshot(ids: string[], filter = all, next = false): FeedSnapshot {
  const rows = ids.map((id) => page(id).rows[0]);
  // Newest first, one minute apart.
  rows.forEach((row) => {
    row.published_at = `2026-12-17T12:${id2(row.id)}:00Z`;
  });
  const last = rows.at(-1);
  return {
    rows,
    bound: { filter, ceiling: "99" },
    next:
      next && last
        ? { ceiling: "99", id: last.id, published_at: last.published_at, backfill: false }
        : null,
    total: ids.length,
    unread: ids.length,
  };
}
const id2 = (id: string) => id.padStart(2, "0");
const unread = { ...all, unread_only: true };
const settings = {
  single_keys: "enabled",
  poll_interval_minutes: "15",
  mark_read_mode: "dwell_1500ms",
  theme: "dark",
  show_prereleases: "off",
  update_checks: "automatic",
  tidy_notes: "on",
  track_models: "off",
  model_notifications: "off",
} as const;

describe("the open view", () => {
  const source = { id: "a", followed: true } as (typeof library.catalog.sources)[0];
  beforeEach(() => {
    library.filter = all;
    library.changed = false;
    library.filling = false;
    library.needsOnboarding = false;
    library.catalog = { sources: [source], categories: [] };
    library.prefs = { dwell_ms: 1500, onboarding_complete: true, settings };
    vi.spyOn(commands, "unreadCounts").mockResolvedValue(
      ok({ total_unread: 0, by_source: {}, by_category: {} }),
    );
    vi.spyOn(commands, "syncStates").mockResolvedValue(
      ok({ checked: null, next_check: null, sources: [], targets: [] }),
    );
    vi.spyOn(commands, "countNewer").mockResolvedValue(ok(0));
  });

  it("lists only categories with a followed source, and leaves one that empties", async () => {
    const category = (id: string, parent: string | null = null) =>
      ({ id, label: id, parent, sort_order: 0, followed: true }) as (typeof library.catalog.categories)[0];
    const categories = [category("ai"), category("tools", "ai"), category("models", "ai"), category("browsers")];
    const sources = [
      { ...source, categories: ["tools"] },
      { ...source, id: "b", categories: ["models"] },
    ];
    library.catalog = { sources, categories };
    const listed = () => library.usedCategories.map(({ id }) => id);
    expect(listed()).toEqual(["ai", "tools", "models"]);

    vi.spyOn(commands, "feed").mockResolvedValue(ok(snapshot([])));
    const change = async (unfollowed: string) => {
      const next = sources.map((item) => ({ ...item, followed: item.id !== unfollowed }));
      vi.spyOn(commands, "changeCatalog").mockResolvedValue(ok({ sources: next, categories }));
      await library.change({ kind: "Order", ids: [] });
    };
    library.filter = { ...all, category_id: "models" };
    await change("a");
    expect([listed(), library.filter.category_id]).toEqual([["ai", "models"], "models"]);
    await change("b");
    expect([listed(), library.filter.category_id]).toEqual([["ai", "tools"], null]);
  });
  it("marks catalog changes as waiting only while a check is pending", async () => {
    let finish!: () => void;
    const catalog = { sources: [], categories: [] };
    vi.spyOn(commands, "changeCatalog").mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = () => resolve({ status: "ok", data: catalog });
        }),
    );
    vi.spyOn(commands, "feed").mockResolvedValue(ok(snapshot([])));
    library.progress.update({ phase: "started", source_ids: ["a"] });
    const pending = library.change({ kind: "Order", ids: [] });
    expect(library.saving).toBe(1);
    expect(library.waiting).toBe(true);
    library.progress.update({
      phase: "checked",
      source_id: "a",
      status: "ok",
      new_count: 0,
      error: null,
    });
    expect(library.waiting).toBe(false);
    finish();
    await pending;
    expect(library.saving).toBe(0);
  });

  it("offers a late arrival that sorts below the first page", async () => {
    vi.spyOn(commands, "feed").mockResolvedValue(ok(snapshot(["9", "8"], all, true)));
    await library.feed.load(all);
    await library.checkFeed();
    expect(library.changed).toBe(false);
    const newer = vi.spyOn(commands, "countNewer").mockResolvedValue(ok(1));
    await library.checkFeed();
    expect(newer).toHaveBeenCalledWith({ filter: all, ceiling: "99" });
    expect(library.changed).toBe(true);
  });

  it("keeps the open note and every loaded page through a catalog change", async () => {
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce(ok(snapshot(["9", "8"], all, true)))
      .mockResolvedValueOnce(ok(snapshot(["7", "6"])));
    vi.spyOn(commands, "changeCatalog").mockResolvedValue(
      ok({ sources: [source], categories: [] }),
    );
    const refresh = vi.spyOn(commands, "refreshAll").mockResolvedValue(ok(null));
    await library.feed.load(all);
    await library.feed.load(all, true);
    library.feed.select("7");
    const open = library.feed.current;
    feed
      .mockResolvedValueOnce(ok(snapshot(["9", "8"], all, true)))
      .mockResolvedValueOnce(ok(snapshot(["7", "6"])));
    await library.change({ kind: "Source", source });
    expect(library.feed.rows.map((row) => row.id)).toEqual(["9", "8", "7", "6"]);
    expect(library.feed.current).toBe(open);
    expect(refresh).not.toHaveBeenCalled();

    // The open note is gone: another is shown, but not marked read by itself.
    feed.mockResolvedValue(ok(snapshot(["9", "8"])));
    const added = { ...source, id: "b" };
    await library.change({ kind: "Source", source: added });
    expect(library.feed.selected).toBe("9");
    expect(library.feed.suppressed).toBe("9");
    expect(refresh).toHaveBeenCalledWith(false);
  });

  it("keeps a note that was just read open in Unread", async () => {
    library.filter = unread;
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce(ok(snapshot(["9", "8", "7"], unread)));
    await library.feed.load(unread);
    library.feed.select("8");
    library.feed.current!.read_at = "2026-12-17T13:00:00Z";
    feed.mockResolvedValueOnce(ok(snapshot(["9", "7"], unread)));
    await library.reload();
    expect(library.feed.rows.map((row) => row.id)).toEqual(["9", "8", "7"]);
    expect(library.feed.selected).toBe("8");
  });

  it("finds the open note again below many new ones", async () => {
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce(ok(snapshot(["5", "4"])));
    await library.feed.load(all);
    library.feed.select("4");
    feed
      .mockResolvedValueOnce(ok(snapshot(["9", "8"], all, true)))
      .mockResolvedValueOnce(ok(snapshot(["7", "6"], all, true)))
      .mockResolvedValueOnce(ok(snapshot(["5", "4"], all, true)));
    await library.reload();
    expect(library.feed.selected).toBe("4");
    expect(library.feed.rows).toHaveLength(6);
    // Once older rows arrive, a missing note is gone.
    feed.mockResolvedValueOnce(ok(snapshot(["9", "8", "7", "6", "5", "3"], all, true)));
    await library.reload();
    expect(library.feed.selected).toBe("9");
    expect(feed).toHaveBeenCalledTimes(5);
  });

  it("does not let an older reply undo a read, or close the note being marked", async () => {
    library.filter = unread;
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce(ok(snapshot(["9", "8"], unread)));
    let marked!: () => void;
    vi.spyOn(commands, "setReleaseRead").mockImplementation(
      () => new Promise((resolve) => (marked = () => resolve(ok(null)))),
    );
    await library.feed.load(unread);
    const toggling = library.toggle(library.feed.rows[0]);
    // The database already has the read, but its reply is still on the way.
    feed.mockResolvedValueOnce(ok(snapshot(["8"], unread)));
    await library.reload();
    expect(library.feed.selected).toBe("9");
    let answer!: () => void;
    feed.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          answer = () => resolve(ok(snapshot(["9", "8"], unread)));
        }),
    );
    const checking = library.checkFeed();
    marked();
    await toggling;
    feed.mockResolvedValueOnce(ok(snapshot(["8"], unread)));
    answer();
    await checking;
    expect(library.feed.rows[0].read_at).not.toBeNull();
  });

  it("stops filling once another view is opened", async () => {
    const feed = vi.spyOn(commands, "feed").mockResolvedValueOnce(ok(snapshot([], unread)));
    library.filter = unread;
    await library.feed.load(unread);
    library.update({ phase: "started", source_ids: ["a"] });
    feed.mockResolvedValueOnce(ok(snapshot(["5"])));
    await library.show(all);
    feed.mockResolvedValue(ok(snapshot(["6", "5"])));
    library.update({ phase: "checked", source_id: "a", status: "ok", new_count: 1, error: null });
    library.update({ phase: "completed", error: null });
    await vi.waitFor(() => expect(library.changed).toBe(true));
    expect(library.feed.rows).toHaveLength(1);
  });

  it.each([unread, all])("marks only the notes the confirmation counted", async (filter) => {
    const at = (ceiling: string, ids: string[]) =>
      ok({ ...snapshot(ids, filter), bound: { filter, ceiling } });
    const feed = vi.spyOn(commands, "feed").mockResolvedValueOnce(at("0", []));
    const mark = vi.spyOn(commands, "markAllRead").mockResolvedValue(ok(null));
    vi.spyOn(commands, "countUnread").mockResolvedValue(ok(1));
    library.filter = filter;
    await library.feed.load(filter);
    library.update({ phase: "started", source_ids: ["a", "b"] });
    const checked = async (source_id: string) => {
      library.update({ phase: "checked", source_id, status: "ok", new_count: 1, error: null });
      await vi.waitFor(() => expect(library.feed.loading).toBe(false));
    };
    feed.mockResolvedValue(at("8", ["8"]));
    await checked("a");
    await library.confirm();
    // Another source answers while the dialog is open.
    feed.mockResolvedValue(at("9", ["9", "8"]));
    await checked("b");
    expect(library.feed.rows).toHaveLength(2);
    await library.markAll();
    expect(mark).toHaveBeenCalledExactlyOnceWith({ filter, ceiling: "8" });
    expect(library.feed.rows[0].read_at).toBeNull();
    library.modal = null;
    library.update({ phase: "completed", error: null });
  });

  it("offers newer rows only, and shows a reopened daily note as unread", async () => {
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce(ok(snapshot(["9", "8"], unread, true)));
    library.filter = unread;
    await library.feed.load(unread);
    library.feed.rows[0].read_at = "2026-12-17T13:00:00Z";
    // Reading 9 moved 7 onto the first page.
    feed.mockResolvedValueOnce(ok(snapshot(["8", "7"], unread, true)));
    await library.checkFeed();
    expect(library.changed).toBe(false);
    feed.mockResolvedValueOnce(ok(snapshot(["9", "8"], unread, true)));
    await library.checkFeed();
    expect(library.changed).toBe(false);
    expect(library.feed.rows[0].read_at).toBeNull();
    feed.mockResolvedValueOnce(ok(snapshot(["10", "9"], unread, true)));
    await library.checkFeed();
    expect(library.changed).toBe(true);
  });

  it("fills an empty feed while the first check is still running", async () => {
    const feed = vi.spyOn(commands, "feed").mockResolvedValueOnce(ok(snapshot([])));
    await library.feed.load(all);
    library.update({ phase: "started", source_ids: ["a", "b"] });
    feed.mockResolvedValueOnce(ok(snapshot(["5"])));
    library.update({ phase: "checked", source_id: "a", status: "ok", new_count: 0, error: null });
    await vi.waitFor(() => expect(library.feed.rows).toHaveLength(1));
    feed.mockResolvedValueOnce(ok(snapshot(["6", "5"])));
    library.update({ phase: "checked", source_id: "b", status: "ok", new_count: 0, error: null });
    await vi.waitFor(() => expect(library.feed.rows).toHaveLength(2));
    expect(library.feed.selected).toBe("5");
    feed.mockResolvedValueOnce(ok(snapshot(["6", "5"])));
    library.update({ phase: "completed", error: null });
    await vi.waitFor(() => expect(library.feed.loading).toBe(false));
    expect(library.changed).toBe(false);
  });

  it("tells a failed load from an empty feed", async () => {
    const feed = vi
      .spyOn(commands, "feed")
      .mockResolvedValueOnce({ status: "error", error: { message: "Locked", field: null } });
    await expect(library.feed.load(all)).rejects.toThrow("Locked");
    expect(library.feed.failed).toBe(true);
    feed.mockResolvedValueOnce(ok(snapshot(["1"])));
    await library.feed.load(all);
    expect(library.feed.failed).toBe(false);
  });

  it("keeps the picker until it is finished, or a backup is imported", async () => {
    vi.spyOn(commands, "feed").mockResolvedValue(ok(snapshot([])));
    vi.spyOn(commands, "refreshAll").mockResolvedValue(ok(null));
    vi.spyOn(commands, "changeCatalog").mockResolvedValue(
      ok({ sources: [source], categories: [] }),
    );
    library.needsOnboarding = true;
    await library.change({ kind: "Source", source });
    expect(library.needsOnboarding).toBe(true);
    await library.change({
      kind: "Import",
      catalog: { sources: [source], categories: [] },
      mode: "Merge",
    });
    expect(library.needsOnboarding).toBe(false);
  });

  it("saves quick setting changes in order and undoes only the failed one", async () => {
    let failed = false;
    const sent: string[] = [];
    vi.spyOn(commands, "setSettings").mockImplementation(async (value) => {
      sent.push(`${value.theme} ${value.tidy_notes} ${value.single_keys}`);
      if (value.tidy_notes === "off" && !failed) {
        failed = true;
        return { status: "error", error: { message: "Busy", field: null } };
      }
      return ok({
        dwell_ms: 1500,
        onboarding_complete: true,
        settings: { ...settings, ...value },
      });
    });
    library.save({ theme: "light" });
    library.save({ tidy_notes: "off" });
    library.save({ single_keys: "disabled" });
    expect(library.prefs!.settings).toMatchObject({ theme: "light", tidy_notes: "off" });
    await library.settingsQueue;
    expect(sent).toEqual(["light on enabled", "light off enabled", "light on disabled"]);
    expect(library.prefs!.settings).toEqual({
      ...settings,
      theme: "light",
      single_keys: "disabled",
    });
    library.error = "";
  });

  it("refreshes models only when tracking is on and tracks overlapping checks", async () => {
    let finishFirst!: () => void;
    let finishSecond!: () => void;
    const refresh = vi
      .spyOn(commands, "refreshModels")
      .mockImplementationOnce(
        () => new Promise((resolve) => (finishFirst = () => resolve(ok(null)))),
      )
      .mockImplementationOnce(
        () => new Promise((resolve) => (finishSecond = () => resolve(ok(null)))),
      );
    vi.spyOn(commands, "setSettings").mockImplementation(async (value) =>
      ok({
        dwell_ms: 1500,
        onboarding_complete: true,
        settings: { ...settings, ...value },
      }),
    );

    await library.refreshModels(true);
    expect(refresh).not.toHaveBeenCalled();

    library.save({ track_models: "on" });
    await library.settingsQueue;
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(library.checkingModels).toBe(true);

    const second = library.refreshModels(true);
    expect(refresh).toHaveBeenCalledTimes(2);
    finishFirst();
    await Promise.resolve();
    await Promise.resolve();
    expect(library.checkingModels).toBe(true);

    finishSecond();
    await second;
    expect(library.checkingModels).toBe(false);

    library.save({ track_models: "off" });
    await library.settingsQueue;
    expect(refresh).toHaveBeenCalledTimes(2);
  });

  it("ignores out-of-order model tracker loads", async () => {
    const empty = (error: string | null) => ({
      labs: [],
      rumours: [],
      released: [],
      rhythms: {},
      changes: [],
      watches: [],
      model_notifications: "off" as const,
      rumour_check: { updated: null, error },
      released_check: { updated: null, error: null },
    });
    let finishOlder!: () => void;
    vi.spyOn(commands, "modelTracker")
      .mockImplementationOnce(
        () => new Promise((resolve) => (finishOlder = () => resolve(ok(empty("stale"))))),
      )
      .mockResolvedValueOnce(ok(empty("fresh")));
    const older = library.loadModels();
    await library.loadModels();
    finishOlder();
    await older;
    expect(library.tracker?.rumour_check.error).toBe("fresh");
    library.tracker = undefined;
  });
});
