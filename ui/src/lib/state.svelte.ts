import { tick } from "svelte";
import { checkNoteLink, type LinkCheckResult } from "./links";
import { productTiles } from "./tiles";
import { allLabs, identity, modelIndex, olderTimestamp, utcDay, type Change as ModelChange, type Watch } from "./models";
import {
  commands,
  events,
  type Catalog_Serialize as Catalog,
  type FeedFilter_Serialize as FeedFilter,
  type FeedSnapshot_Serialize as FeedSnapshot,
  type Preferences_Serialize as Preferences,
  type Health_Serialize as Health,
  type SyncEvent_Serialize as SyncEvent,
  type UnreadCounts,
  type ReleaseSummary_Serialize as ReleaseSummary,
  type Settings_Serialize as Settings,
  type CommandError_Serialize as CommandError,
  type CatalogChange_Deserialize as Change,
  type Source_Serialize as Source,
  type Category_Serialize as Category,
  type ModelTracker_Serialize as ModelTracker,
  type WireTimestamp,
} from "./bindings";

export const all: FeedFilter = {
  category_id: null,
  source_id: null,
  unread_only: false,
  search: null,
};
export type Scope = Pick<FeedFilter, "category_id" | "source_id">;
type Reply<T> =
  { status: "ok"; data: T } | { status: "error"; error: CommandError };
export class RequestError extends Error {
  readonly field: CommandError["field"];
  constructor(error: CommandError) {
    super(error.message);
    this.field = error.field;
  }
}
export async function request<T>(promise: Promise<Reply<T>>) {
  const result = await promise;
  if (result.status === "error") throw new RequestError(result.error);
  return result.data;
}
export function errorMessage(error: unknown, fallback: string) {
  return error instanceof Error ? error.message : fallback;
}
function sameScope(left: Scope, right: Scope) {
  return (
    left.source_id === right.source_id && left.category_id === right.category_id
  );
}

/** Add the next page. A publisher may have moved a loaded row past the cursor. */
function extend(page: FeedSnapshot, more: FeedSnapshot) {
  const loaded = new Set(page.rows.map((row) => row.id));
  page.rows.push(...more.rows.filter((row) => !loaded.has(row.id)));
  page.next = more.next;
  page.total = more.total;
  page.unread = more.unread;
}

export class Feed {
  page = $state<FeedSnapshot>();
  loading = $state(false);
  failed = $state(false);
  selected = $state<string>();
  suppressed = $state<string>();
  rows = $derived(this.page?.rows ?? []);
  current = $derived(this.rows.find((row) => row.id === this.selected));
  revision = 0;
  /** Completed read changes. A reply from before one of them is out of date. */
  marks = 0;
  marking = new Set<string>();

  /** Ask again if a note was marked read or unread while waiting for the answer. */
  async upToDate<T>(ask: () => Promise<T>) {
    for (;;) {
      const marks = this.marks;
      const reply = await ask();
      if (marks === this.marks) return reply;
    }
  }

  async load(filter: FeedFilter, append = false) {
    if (append && (this.loading || !this.page?.next)) return;
    const revision = ++this.revision;
    this.loading = true;
    this.failed = false;
    if (!append) {
      this.page = undefined;
      this.select(undefined);
    }
    try {
      const page = await this.upToDate(() =>
        request(commands.feed(filter, this.page?.next ?? null)),
      );
      if (revision !== this.revision) return;
      if (this.page) extend(this.page, page);
      else {
        this.page = page;
        this.select(page.rows[0]?.id);
      }
    } catch (error) {
      if (revision === this.revision) this.failed = !this.page;
      throw error;
    } finally {
      if (revision === this.revision) this.loading = false;
    }
  }

  /**
   * Fetch the same view again in place: the open note, the rows loaded so far and the scroll
   * position stay. `keep` can hold on to an open note that the view no longer lists.
   */
  async reload(
    filter: FeedFilter,
    keep: (open: ReleaseSummary) => boolean = () => false,
  ) {
    if (!this.page) return this.load(filter);
    const revision = ++this.revision;
    this.loading = true;
    try {
      const page = await this.upToDate(async () => {
        const page = await request(commands.feed(filter, null));
        while (
          page.next &&
          revision === this.revision &&
          (page.rows.length < this.rows.length || this.openIsBelow(page))
        )
          extend(page, await request(commands.feed(filter, page.next)));
        return page;
      });
      if (revision !== this.revision) return;
      const open = this.current;
      // Reuse the loaded rows, so an open note that did not change is not loaded again.
      const loaded = new Map(this.page.rows.map((row) => [row.id, row]));
      const rows = page.rows.map((row) => {
        const known = loaded.get(row.id);
        return known ? Object.assign(known, row) : row;
      });
      if (open && !rows.includes(open) && keep(open)) {
        const later = rows.findIndex(
          (row) => Date.parse(row.published_at) < Date.parse(open.published_at),
        );
        rows.splice(later < 0 ? rows.length : later, 0, open);
      }
      Object.assign(this.page, page, { rows });
      if (!this.current) {
        this.select(rows[0]?.id);
        // Nobody chose this note, so only opening it on purpose marks it read.
        if (open) this.suppressed = this.selected;
      }
    } finally {
      if (revision === this.revision) this.loading = false;
    }
  }

  /** Whether the open note may still follow the last row of a page. */
  private openIsBelow({ rows, next }: FeedSnapshot) {
    const open = this.current;
    if (!open || !next || rows.some((row) => row.id === open.id)) return false;
    if (this.page?.bound.filter.unread_only && open.read_at) return false;
    // Undated notes can sort below their estimated date.
    return (
      open.published_at_estimated ||
      Date.parse(open.published_at) <= Date.parse(next.published_at)
    );
  }

  /** Whether a fresh first page holds rows that belong above the end of this view. */
  hasNewer(first: FeedSnapshot) {
    const loaded = new Set(this.rows.map((row) => row.id));
    const next = this.page?.next;
    const last = first.rows.findLastIndex((row) => loaded.has(row.id));
    return first.rows.some(
      (row, index) =>
        !loaded.has(row.id) &&
        // Reading notes in Unread pulls the next page's rows into the first one.
        (!next ||
          index < last ||
          (!row.published_at_estimated &&
            Date.parse(row.published_at) > Date.parse(next.published_at))),
    );
  }

  select(id?: string) {
    if (this.selected === id) return;
    this.selected = id;
    this.suppressed = undefined;
    if (this.page?.bound.filter.unread_only) {
      const page = this.page;
      const before = page.rows.length;
      page.rows = page.rows.filter((row) => !row.read_at || row.id === id);
      const removed = before - page.rows.length;
      if (removed > 0) page.total = Math.max(page.unread, page.total - removed);
    }
  }
}

export class Progress {
  pending = $state<string[]>([]);
  checking = $state<string[]>([]);
  total = $state(0);
  newCount = $state(0);
  hadError = $state(false);
  recentlyChecked = $state(false);
  update(event: SyncEvent) {
    switch (event.phase) {
      case "started":
        if (!this.pending.length) {
          this.total = 0;
          this.newCount = 0;
          this.hadError = false;
          this.recentlyChecked = false;
        }
        this.total += event.source_ids.length;
        this.pending.push(...event.source_ids);
        break;
      case "recently_checked":
        this.recentlyChecked = true;
        break;
      case "checking":
        this.checking.push(event.source_id);
        break;
      case "checked":
        this.newCount += event.new_count;
        if (event.error) this.hadError = true;
        this.checking = this.checking.filter((id) => id !== event.source_id);
        this.pending = this.pending.filter((id) => id !== event.source_id);
        break;
      case "failed":
        this.hadError = true;
        this.checking = this.checking.filter((id) => id !== event.source_id);
        this.pending = this.pending.filter((id) => id !== event.source_id);
        break;
    }
  }
}

class Library {
  feed = new Feed();
  progress = new Progress();
  catalog = $state<Catalog>({ sources: [], categories: [] });
  sourceLibrary = $state<Catalog>({ sources: [], categories: [] });
  counts = $state<UnreadCounts>({
    total_unread: 0,
    by_source: {},
    by_category: {},
  });
  prefs = $state<Preferences>();
  health = $state<Health>({
    sources: [],
    checked: null,
    next_check: null,
    targets: [],
  });
  previous = $state<WireTimestamp | null>(null);
  filter = $state<FeedFilter>(all);
  /** The model tracker is open instead of the releases, which keep their filter. */
  showingModels = $state(false);
  tracker = $state<ModelTracker>();
  /** Goes up when Models is opened, so that it starts from its list. */
  modelPage = $state(0);
  modelIndex = $derived(modelIndex(this.tracker));
  modelLabs = $derived(this.tracker ? allLabs(this.tracker) : []);
  labNames = $derived(new Map(this.modelLabs.map(({ id, name }) => [id, name])));
  labTiles = $derived(productTiles(this.modelLabs));
  private modelChecks = $state(0);
  checkingModels = $derived(this.modelChecks > 0);
  /** When both model lists were last up to date. */
  modelsChecked = $derived(
    this.tracker?.rumour_check.updated && this.tracker.released_check.updated
      ? olderTimestamp(
          this.tracker.rumour_check.updated,
          this.tracker.released_check.updated,
        )
      : null,
  );
  changed = $state(false);
  error = $state("");
  notice = $state("");
  noticeTimer?: ReturnType<typeof setTimeout>;
  manualRefresh = false;
  now = $state(Date.now());
  /** The current day, as days since 1970 in UTC. */
  today = $derived(utcDay(this.now));
  editor = $state<Source | Category>();
  browsingLibrary = $state(false);
  saving = $state(0);
  waiting = $derived(this.saving > 0 && this.progress.pending.length > 0);
  /** Stays on until the picker is finished, even if a source is saved from the form. */
  needsOnboarding = $state(false);
  /** The view was empty when this check began, so it fills in as sources arrive. */
  filling = false;
  savedSettings?: Settings;
  unsaved: Partial<Settings>[] = [];
  settingsQueue = Promise.resolve();
  tab = $state<"general" | "catalog" | "shortcuts">("general");
  modal = $state<"palette" | "settings" | "markAll" | null>(null);
  markAllCount = $state(0);
  /** What `markAllCount` counted. Notes that arrive while the dialog is open are not in it. */
  private markAllBound?: FeedSnapshot["bound"];
  focused = $state(document.hasFocus());
  tiles = $derived(productTiles(this.catalog.sources));
  sources = $derived(
    new Map(this.catalog.sources.map((source) => [source.id, source])),
  );
  categories = $derived(
    new Map(this.catalog.categories.map((category) => [category.id, category])),
  );
  /** Categories with a followed source in them, or in one below them. */
  usedCategories = $derived.by(() => {
    const used = new Set<string>();
    for (const source of this.catalog.sources) {
      if (!source.followed) continue;
      for (let id of source.categories as (string | null)[])
        while (id && !used.has(id)) {
          used.add(id);
          id = this.categories.get(id)?.parent ?? null;
        }
    }
    return this.catalog.categories.filter(({ id }) => used.has(id));
  });
  title = $derived(
    this.showingModels
      ? "Models"
      : this.sources.get(this.filter.source_id ?? "")?.name ??
        this.categories.get(this.filter.category_id ?? "")?.label ??
        (this.filter.unread_only ? "Unread releases" : "All releases"),
  );
  countRequest = 0;
  healthRequest = 0;
  modelsRequest = 0;

  notify(message: string) {
    clearTimeout(this.noticeTimer);
    this.notice = message;
    if (!message) return;
    this.noticeTimer = setTimeout(() => {
      this.notice = "";
    }, 4000);
  }
  report = (error: unknown) => {
    this.notify("");
    this.error = errorMessage(error, "Could not complete this action.");
  };
  selectResult(snapshot: FeedSnapshot, id: string) {
    // Adopt the exact page the palette showed, even if new releases arrived.
    this.showingModels = false;
    this.filter = snapshot.bound.filter;
    this.changed = false;
    this.filling = false;
    this.feed.revision++;
    this.feed.loading = false;
    this.feed.failed = false;
    this.feed.page = snapshot;
    this.feed.select(id);
    this.status().catch(this.report);
  }
  async start() {
    await Promise.all([
      events.syncEvent.listen(({ payload }) => this.update(payload)),
      events.unreadChanged.listen(() => this.count().catch(this.report)),
      events.openModels.listen(() => this.openModels()),
      events.modelsChecked.listen(() => this.loadModels().catch(this.report)),
    ]);
    await Promise.all([
      request(commands.catalog()).then((value) => (this.catalog = value)),
      request(commands.sourceLibrary()).then(
        (value) => (this.sourceLibrary = value),
      ),
      request(commands.getSettings()).then((value) => (this.prefs = value)),
      request(commands.visit()).then((value) => (this.previous = value)),
      this.count(),
      this.status(),
      this.loadModels().catch(this.report),
      this.feed.load(all),
    ]);
    this.needsOnboarding =
      this.prefs?.onboarding_complete === false &&
      this.catalog.sources.length === 0;
    await tick();
    if (!this.needsOnboarding) {
      requestAnimationFrame(() => this.refresh(all, false));
    }
  }
  async count() {
    const sequence = ++this.countRequest;
    const value = await request(commands.unreadCounts());
    if (sequence === this.countRequest) this.counts = value;
  }
  async status() {
    const sequence = ++this.healthRequest;
    const value = await request(commands.syncStates(this.filter.category_id));
    if (sequence === this.healthRequest) this.health = value;
  }
  update(event: SyncEvent) {
    if (event.phase === "started" && !this.progress.pending.length)
      this.filling = !this.feed.rows.length && !this.feed.loading;
    this.progress.update(event);
    // A source's first check reports nothing new, so go by its status.
    if (event.phase === "checked" && event.status === "ok" && this.filling)
      this.reload().catch(this.report);
    if (
      event.phase === "failed" ||
      (event.phase === "completed" && event.error)
    )
      this.error = event.error ?? "";
    if (event.phase === "checked" || event.phase === "completed")
      this.status().catch(this.report);
    if (event.phase === "completed" && !this.progress.pending.length) {
      if (this.manualRefresh) {
        this.manualRefresh = false;
        if (!event.error && !this.progress.hadError) {
          const added = this.progress.newCount;
          this.notify(
            added > 0
              ? `${added} new ${added === 1 ? "release" : "releases"}`
              : !this.progress.total && this.progress.recentlyChecked
                ? "Checked less than 5 minutes ago"
                : "Up to date",
          );
        }
      }
      this.checkFeed().catch(this.report);
    }
  }
  /** Refresh the view without losing the reader's place. */
  reload() {
    this.changed = false;
    // Reading a note takes it out of Unread, but not from under the reader.
    return this.feed.reload(
      this.filter,
      (open) =>
        this.filter.unread_only &&
        (!!open.read_at || this.feed.marking.has(open.id)) &&
        !!this.sources.get(open.source_id)?.followed,
    );
  }
  async checkFeed() {
    if (this.filling) {
      this.filling = false;
      return this.reload();
    }
    const revision = this.feed.revision;
    const bound = $state.snapshot(this.feed.page?.bound);
    const [first, newer] = await Promise.all([
      this.feed.upToDate(() => request(commands.feed(this.filter, null))),
      bound ? request(commands.countNewer(bound)) : 0,
    ]);
    if (revision !== this.feed.revision || this.feed.loading) return;
    if (!this.feed.rows.length && first.rows.length)
      await this.feed.load(this.filter);
    else {
      // A late arrival with an old date sorts below the first page.
      this.changed = newer > 0 || this.feed.hasNewer(first);
      // A daily note that gained posts keeps its id and becomes unread again.
      const fresh = new Map(first.rows.map((row) => [row.id, row]));
      for (const row of this.feed.rows)
        Object.assign(row, fresh.get(row.id));
      if (this.feed.page && !this.changed) {
        this.feed.page.total = first.total;
        this.feed.page.unread = first.unread;
      }
    }
  }
  async loadModels() {
    const sequence = ++this.modelsRequest;
    const value = await request(commands.modelTracker());
    if (sequence === this.modelsRequest) this.tracker = value;
  }
  async watchModel(watch: Watch, watching: boolean) {
    await request(commands.setModelWatch(watch, watching));
    await this.loadModels();
  }
  async seeChanges(changes: ModelChange[], all = false) {
    const through = this.tracker?.changes[0]?.id;
    if (!through || !changes.length) return;
    const models = new Map(changes.map((item) => [identity(item), item]));
    try {
      if (all) await request(commands.markAllModelChangesSeen(through));
      else {
        for (const { lab, key } of models.values())
          await request(commands.markModelChangesSeen(lab, key, through));
      }
    } finally {
      // Read back even a partially successful filtered mark. A refresh may
      // have renamed the model or added changes above the saved bound.
      await this.loadModels();
    }
  }

  /** Does nothing while the tracker is off. */
  async refreshModels(force: boolean) {
    if (this.prefs && this.prefs.settings.track_models !== "on") return;
    this.modelChecks++;
    try {
      await request(commands.refreshModels(force));
    } catch (error) {
      this.report(error);
    } finally {
      this.modelChecks--;
    }
  }
  openModels() {
    this.modelPage++;
    this.showingModels = true;
    this.refreshModels(false);
  }
  refresh(scope: Scope, force = true) {
    if (!scope.source_id && !scope.category_id) this.refreshModels(force);
    if (force) this.manualRefresh = true;
    const { source_id, category_id } = scope;
    return request(
      source_id
        ? commands.refreshSource(source_id, force)
        : category_id
          ? commands.refreshCategory(category_id, force)
          : commands.refreshAll(force),
    ).catch((error) => {
      if (force) this.manualRefresh = false;
      this.report(error);
    });
  }
  manage(editor?: Source | Category) {
    this.browsingLibrary = false;
    this.editor = editor;
    this.tab = "catalog";
    this.modal = "settings";
  }
  openLibrary() {
    this.editor = undefined;
    this.browsingLibrary = true;
    this.tab = "catalog";
    this.modal = "settings";
  }
  openSettings(tab: "general" | "catalog" | "shortcuts" = "general") {
    this.browsingLibrary = false;
    this.tab = tab;
    this.modal = "settings";
  }
  async addFromLibrary(
    sourceIds: string[],
    customSources: Source[],
    completeOnboarding = false,
  ) {
    this.saving++;
    try {
      this.catalog = await request(
        commands.addLibrarySources(sourceIds, customSources, completeOnboarding),
      );
      if (completeOnboarding) this.needsOnboarding = false;
    } finally {
      this.saving--;
    }
    await Promise.all([this.count(), this.status(), this.reload()]);
    const totalAdded = sourceIds.length + customSources.length;
    if (!completeOnboarding && totalAdded > 0) {
      this.notify(
        `Added ${totalAdded} ${totalAdded === 1 ? "source" : "sources"}`,
      );
    }
    if (totalAdded > 0 || completeOnboarding) {
      this.refresh(all, false);
    }
  }
  async change(change: Change) {
    const added =
      change.kind === "Import" ||
      (change.kind === "Source" && !this.sources.has(change.source.id));
    this.saving++;
    try {
      this.catalog = await request(commands.changeCatalog(change));
    } finally {
      this.saving--;
    }
    // A restored backup already says what to follow.
    if (change.kind === "Import" && this.catalog.sources.length)
      this.needsOnboarding = false;
    const { source_id, category_id } = this.filter;
    if (
      (source_id && !this.sources.has(source_id)) ||
      (category_id &&
        !this.usedCategories.some(({ id }) => id === category_id))
    )
      this.filter = { ...this.filter, category_id: null, source_id: null };
    await Promise.all([this.count(), this.status(), this.reload()]);
    // Only sources that are due are checked, so this fetches the new ones.
    if (added) this.refresh(all, false);
    switch (change.kind) {
      case "Source":
        this.notify("Source saved");
        break;
      case "Category":
        this.notify("Category saved");
        break;
      case "RemoveSource":
        this.notify("Source removed");
        break;
      case "RemoveCategory":
        this.notify("Category removed");
        break;
      case "Import":
        this.notify("Catalog imported");
        break;
    }
  }
  async confirm(scope: Scope = this.filter) {
    const target = {
      ...this.filter,
      source_id: scope.source_id,
      category_id: scope.category_id,
    };
    if (this.showingModels || !sameScope(target, this.filter))
      await this.show(target, false);
    if (!sameScope(target, this.filter) || this.feed.loading || !this.feed.page)
      return;
    const page = this.feed.page;
    const bound = $state.snapshot(page.bound);
    const count = await request(commands.countUnread(bound));
    if (page !== this.feed.page) return;
    if (!count) {
      this.error = "No unread releases in " + this.title;
      return;
    }
    this.markAllCount = count;
    this.markAllBound = bound;
    this.modal = "markAll";
  }
  show(filter: FeedFilter, check = true) {
    this.showingModels = false;
    const categoryChanged = this.filter.category_id !== filter.category_id;
    this.filter = filter;
    this.filling = false;
    if (categoryChanged) {
      this.health.targets = [];
      this.status().catch(this.report);
    }
    this.changed = false;
    const loaded = this.feed.load(filter).catch(this.report);
    if (check && (filter.source_id || filter.category_id))
      this.refresh(filter, false);
    return loaded;
  }
  /** Show a setting at once, and save changes in the order they were made. */
  save(change: Partial<Settings>) {
    if (!this.prefs) return;
    if (!this.unsaved.length) this.savedSettings = this.prefs.settings;
    this.unsaved.push(change);
    this.prefs.settings = { ...this.prefs.settings, ...change };
    this.settingsQueue = this.settingsQueue.then(() => this.sendSettings());
  }
  private async sendSettings() {
    const before = this.savedSettings!;
    let reply: Preferences | undefined;
    try {
      reply = await request(
        commands.setSettings({ ...before, ...this.unsaved[0] }),
      );
      this.savedSettings = reply.settings;
    } catch (error) {
      this.report(error);
    }
    this.unsaved.shift();
    const saved = this.savedSettings!;
    this.prefs = {
      ...(reply ?? this.prefs!),
      settings: Object.assign({}, saved, ...this.unsaved),
    };
    if (before.poll_interval_minutes !== saved.poll_interval_minutes)
      this.status().catch(this.report);
    if (before.track_models !== saved.track_models && saved.track_models === "on")
      this.refreshModels(true);
    if (before.show_prereleases !== saved.show_prereleases) {
      this.count().catch(this.report);
      this.reload().catch(this.report);
    }
  }
  async toggle(row: ReleaseSummary) {
    const read = !row.read_at;
    if (!read) this.feed.suppressed = row.id;
    if (read) this.feed.marking.add(row.id);
    try {
      await request(commands.setReleaseRead(row.id, read));
    } finally {
      this.feed.marking.delete(row.id);
    }
    this.feed.marks++;
    const current = this.feed.rows.find((item) => item.id === row.id);
    if (current) {
      const wasRead = !!current.read_at;
      current.read_at = read ? new Date().toISOString() : null;
      if (this.feed.page && wasRead !== read)
        this.feed.page.unread = Math.max(
          0,
          this.feed.page.unread + (read ? -1 : 1),
        );
    }
  }
  async markAll() {
    const page = this.feed.page;
    const bound = this.markAllBound;
    if (!page || !bound) return;
    const marked = this.markAllCount;
    await request(commands.markAllRead(bound));
    this.feed.marks++;
    if (page !== this.feed.page) return;
    this.notify(
      `Marked ${marked} ${marked === 1 ? "release" : "releases"} as read`,
    );
    if (this.filter.unread_only) return this.show(this.filter);
    if (page.bound.ceiling !== bound.ceiling) return this.reload();
    for (const row of page.rows) row.read_at ??= new Date().toISOString();
    page.unread = 0;
  }
  pendingLink = $state<
    (Extract<LinkCheckResult, { confirm: true }> & { href: string }) | null
  >(null);

  openNoteLink(href: string, official: boolean, text = "") {
    const check = checkNoteLink(href, text, official);
    if (check.confirm) this.pendingLink = { ...check, href };
    else this.open(href);
  }

  open(url: string) {
    request(commands.openLink(url)).catch(this.report);
  }
}
export const library = new Library();
