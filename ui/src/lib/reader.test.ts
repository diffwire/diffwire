import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import {
  commands,
  type ReleaseDetail_Serialize as ReleaseDetail,
  type ReleaseSummary_Serialize as ReleaseSummary,
  type Source_Serialize as Source,
  type TidySection_Serialize as TidySection,
} from "./bindings";
import { library as lib } from "./state.svelte";
import FeedList from "./FeedList.svelte";
import { highlight } from "./highlight";
import Reader from "./Reader.svelte";

vi.mock("./highlight", async (original) => {
  const actual = await original<typeof import("./highlight")>();
  return { ...actual, highlight: vi.fn(actual.highlight) };
});

const source: Source = {
  id: "codex",
  name: "Codex",
  vendor: "OpenAI",
  official: true,
  official_web_url: "https://developers.openai.com/codex/changelog",
  followed: true,
  categories: ["ai-coding-tools"],
  adapter: "html_scraper",
  url: "https://developers.openai.com/codex/changelog",
  repo: null,
  selectors: null,
  product_filter: null,
  refresh_minutes: null,
};

function makeSection(
  partial: Partial<TidySection> & Pick<TidySection, "kind" | "title">,
): TidySection {
  const items = partial.items ?? [];
  return {
    prose_markdown: null,
    prose_after: [],
    items,
    count: partial.count ?? items.length,
    item_noun: partial.item_noun ?? "changes",
    collapsed:
      partial.collapsed ??
      (partial.kind === "full_changelog" || partial.kind === "maintenance"),
    emphasized:
      partial.emphasized ??
      (partial.kind === "breaking_changes" || partial.kind === "security"),
    ...partial,
  };
}

function summary(
  id: string,
  title = "Codex CLI 1.2.0",
  display_title = "1.2.0",
): ReleaseSummary {
  const at = "2026-12-19T12:00:00Z";
  return {
    id,
    source_id: source.id,
    external_id: id,
    version: "1.2.0",
    title,
    display_title,
    published_at: at,
    published_at_estimated: false,
    published_time_known: true,
    official: true,
    channel: "stable",
    first_seen_at: at,
    fetched_at: at,
    read_at: at,
    excerpt: "",
  };
}

function detail(id: string): ReleaseDetail {
  const at = "2026-12-19T12:00:00Z";
  return {
    id,
    official: true,
    first_seen_at: at,
    read_at: at,
    release: {
      source_id: source.id,
      external_id: id,
      version: "1.2.0",
      title: "Codex CLI 1.2.0",
      published_at: at,
      published_at_estimated: false,
      published_time_known: true,
      channel: "stable",
      fetched_at: at,
      url: "https://github.com/openai/codex/releases/tag/v1.2.0",
      body_markdown:
        "## What's Changed\n\n* Raw original change by @alice in #12\n\n## New Contributors\n* @alice made their first contribution",
      body_plain: "Raw original change",
      content_hash: "hash",
    },
    tidy: {
      title: "1.2.0",
      sections: [
        makeSection({
          kind: "other_changes",
          title: "Other Changes",
          item_noun: "changes",
          items: [{ tags: [], markdown: "Tidied change item" }],
        }),
      ],
      footer_markdown: null,
      credits_markdown:
        "- [@alice](https://github.com/alice) made their first contribution",
      contributor_count: 1,
      partial_changes: null,
      has_changes: true,
    },
  };
}

async function settle() {
  for (let i = 0; i < 6; i++) {
    await tick();
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

beforeEach(() => {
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
    },
  };
  lib.filter = {
    category_id: null,
    source_id: null,
    unread_only: false,
    search: null,
  };
  vi.spyOn(commands, "getRelease").mockImplementation(async (id) => ({
    status: "ok",
    data: detail(id),
  }));
});

afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

it("renders tidy view with collapsed Contributors disclosure, no key points, and flips per-note to original", async () => {
  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(Reader, {
    target,
    props: { row: summary("rel-1"), source },
  });
  try {
    await settle();
    const toggle = target.querySelector<HTMLButtonElement>(
      'button[role="switch"]',
    );
    expect(toggle?.getAttribute("aria-checked")).toBe("false");
    expect(target.querySelector("h1")?.textContent?.trim()).toBe("1.2.0");
    expect(target.querySelector(".tidy-sections")?.textContent).toContain(
      "Tidied change item",
    );
    expect(
      target.querySelector(".tidy-section[data-kind=other_changes] h2"),
    ).toBeNull();
    const credits = target.querySelector<HTMLDetailsElement>(
      "details.credits:not(.tidy-collapsed)",
    );
    expect(credits).toBeTruthy();
    expect(credits?.open).toBe(false);
    expect(credits?.querySelector("summary")?.textContent).toContain(
      "Contributors (1)",
    );
    expect(
      credits?.querySelector<HTMLAnchorElement>("a")?.getAttribute("href"),
    ).toBe("https://github.com/alice");

    // Flip just this note to original.
    toggle?.click();
    flushSync();
    await settle();
    expect(toggle?.getAttribute("aria-checked")).toBe("true");
    expect(target.querySelector("h1")?.textContent?.trim()).toBe(
      "Codex CLI 1.2.0",
    );
    expect(target.querySelector("details.credits")).toBeNull();
    expect(target.querySelector(".prose")?.textContent).toContain(
      "Raw original change by @alice in #12",
    );

    // Flip back to tidy.
    toggle?.click();
    flushSync();
    await settle();
    expect(toggle?.getAttribute("aria-checked")).toBe("false");
    expect(target.querySelector("details.credits")).toBeTruthy();
  } finally {
    unmount(component);
  }
});

it("renders canonical sections in order with emphasis, tags, collapsed Maintenance, and Show all N", async () => {
  const fourteenFixes = Array.from({ length: 14 }, (_, idx) => ({
    tags: idx === 0 ? ["VSCode"] : idx === 11 ? ["Windows"] : [],
    markdown: `Fixed issue #${idx + 1} with \`code\` and [PR](https://github.com/org/repo/pull/${idx + 1}) <script>bad()</script>`,
  }));
  vi.mocked(commands.getRelease).mockResolvedValueOnce({
    status: "ok",
    data: {
      ...detail("rel-sections"),
      tidy: {
        title: "2.0.0",
        sections: [
          makeSection({
            kind: "highlights",
            title: "Highlights",
            item_noun: "highlights",
            prose_markdown: "Publisher intro summary.",
            prose_after: [[1, "### Next feature"]],
            items: [
              { tags: [], markdown: "**Headline** feature" },
              { tags: [], markdown: "Second detail" },
            ],
          }),
          makeSection({
            kind: "new_features",
            title: "New Features",
            item_noun: "features",
            items: [
              {
                tags: ["Desktop 1.12.1+", "iPhone 1.30.0+"],
                markdown: "Added multi-platform sync",
              },
            ],
          }),
          makeSection({
            kind: "fixed",
            title: "Fixed",
            item_noun: "fixes",
            items: fourteenFixes,
          }),
          makeSection({
            kind: "breaking_changes",
            title: "Breaking Changes",
            item_noun: "breaking changes",
            items: [{ tags: ["api"], markdown: "Dropped legacy v1 endpoint" }],
          }),
          makeSection({
            kind: "security",
            title: "Security",
            item_noun: "security fixes",
            items: [{ tags: [], markdown: "Patched token leak" }],
          }),
          ...["Language", "Compatibility Notes"].map((title) =>
            makeSection({
              kind: "publisher",
              title,
              items: Array.from({ length: 12 }, (_, index) => ({
                tags: [],
                markdown: title + " item " + index,
              })),
            }),
          ),
          makeSection({
            kind: "other_changes",
            title: "Other Changes",
            item_noun: "changes",
            items: [{ tags: [], markdown: "Press `Ctrl+K` for palette" }],
          }),
          makeSection({
            kind: "full_changelog",
            title: "Full changelog",
            item_noun: "changes",
            items: [
              {
                tags: ["tui"],
                markdown:
                  "Add compact footer ([#68059](https://github.com/openai/codex/pull/68059))",
              },
            ],
          }),
          makeSection({
            kind: "maintenance",
            title: "Maintenance",
            item_noun: "maintenance items",
            items: [{ tags: ["deps"], markdown: "Bump serde" }],
          }),
        ],
        footer_markdown:
          "**Full Changelog**: https://github.com/org/repo/compare/v1.0.0...v2.0.0",
        credits_markdown: "[@alice](https://github.com/alice)",
        contributor_count: 1,
        partial_changes: null,
        has_changes: true,
      },
    },
  });

  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(Reader, {
    target,
    props: { row: summary("rel-sections", "v2.0.0", "2.0.0"), source },
  });
  try {
    await settle();

    expect(target.textContent).toMatch(
      /Headline feature[\s\S]*Next feature[\s\S]*Second detail/,
    );
    // 1. Canonical section order.
    const kinds = Array.from(
      target.querySelectorAll<HTMLElement>(".tidy-section"),
    ).map((el) => el.dataset.kind);
    expect(kinds).toEqual([
      "highlights",
      "new_features",
      "fixed",
      "breaking_changes",
      "security",
      "publisher:Language",
      "publisher:Compatibility Notes",
      "other_changes",
      "full_changelog",
      "maintenance",
    ]);

    // 2. Breaking Changes and Security are visually emphasised; others are not.
    expect(
      target
        .querySelector('.tidy-section[data-kind="breaking_changes"]')
        ?.getAttribute("data-emphasized"),
    ).toBe("true");
    expect(
      target
        .querySelector('.tidy-section[data-kind="security"]')
        ?.getAttribute("data-emphasized"),
    ).toBe("true");
    expect(
      target
        .querySelector('.tidy-section[data-kind="fixed"]')
        ?.getAttribute("data-emphasized"),
    ).toBeNull();

    // 3. Area tags render at start of line, and inline markdown + sanitisation stay intact.
    const nfTags = Array.from(
      target.querySelectorAll(
        '.tidy-section[data-kind="new_features"] .area-tag',
      ),
    ).map((el) => el.textContent);
    expect(nfTags).toEqual(["Desktop 1.12.1+", "iPhone 1.30.0+"]);

    const fixedSection = target.querySelector(
      '.tidy-section[data-kind="fixed"]',
    )!;
    expect(fixedSection.querySelector("script")).toBeNull();
    expect(fixedSection.querySelector("code")?.textContent).toBe("code");
    expect(fixedSection.querySelector("a")?.getAttribute("href")).toBe(
      "https://github.com/org/repo/pull/1",
    );
    expect(fixedSection.querySelector(".area-tag")?.textContent).toBe("VSCode");

    // 4. Long section truncates at 10 items with "Show all 14 fixes" button.
    expect(fixedSection.querySelectorAll("li.tidy-item")).toHaveLength(10);
    const showAll =
      fixedSection.querySelector<HTMLButtonElement>("button.show-all");
    expect(showAll?.textContent?.trim()).toBe("Show all 14 fixes");

    showAll?.click();
    flushSync();
    await settle();
    expect(fixedSection.querySelectorAll("li.tidy-item")).toHaveLength(14);
    expect(fixedSection.querySelector("button.show-all")).toBeNull();
    expect(
      fixedSection
        .querySelectorAll("li.tidy-item")[11]
        .querySelector(".area-tag")?.textContent,
    ).toBe("Windows");

    const topics = target.querySelectorAll<HTMLElement>(
      '.tidy-section[data-kind^="publisher:"]',
    );
    topics[1].querySelector<HTMLButtonElement>("button.show-all")?.click();
    flushSync();
    await settle();
    expect(topics[0].querySelectorAll("li.tidy-item")).toHaveLength(10);
    expect(topics[1].querySelectorAll("li.tidy-item")).toHaveLength(12);

    // 5. Full changelog, Maintenance, and Contributors stay collapsed by default.
    const fullChangelog = target.querySelector<HTMLDetailsElement>(
      'details.tidy-collapsed[data-kind="full_changelog"]',
    );
    expect(fullChangelog).toBeTruthy();
    expect(fullChangelog?.open).toBe(false);
    expect(fullChangelog?.querySelector("summary")?.textContent).toContain(
      "Full changelog (1)",
    );

    const maintenance = target.querySelector<HTMLDetailsElement>(
      'details.tidy-collapsed[data-kind="maintenance"]',
    );
    expect(maintenance).toBeTruthy();
    expect(maintenance?.open).toBe(false);
    expect(maintenance?.querySelector("summary")?.textContent).toContain(
      "Maintenance (1)",
    );

    expect(
      target.querySelector(".tidy-section[data-kind=other_changes] h2"),
    ).not.toBeNull();
    const credits = target.querySelector<HTMLDetailsElement>(
      "details.credits:not(.tidy-collapsed)",
    );
    expect(credits).toBeTruthy();
    expect(credits?.open).toBe(false);

    // 6. Footer compare link is preserved.
    expect(target.querySelector(".tidy-footer")?.textContent).toContain(
      "Full Changelog",
    );
  } finally {
    unmount(component);
  }
});

it("hides Show original switch when tidy made no meaningful changes, and respects tidy_notes off", async () => {
  vi.mocked(commands.getRelease).mockResolvedValueOnce({
    status: "ok",
    data: {
      ...detail("rel-unchanged"),
      tidy: {
        title: "1.2.0",
        sections: [
          makeSection({
            kind: "improved",
            title: "Improved",
            item_noun: "improvements",
            items: [{ tags: [], markdown: "Already clean item" }],
          }),
        ],
        footer_markdown: null,
        credits_markdown: null,
        contributor_count: 0,
        partial_changes: null,
        has_changes: false,
      },
    },
  });
  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(Reader, {
    target,
    props: { row: summary("rel-unchanged"), source },
  });
  try {
    await settle();
    expect(target.querySelector('button[role="switch"]')).toBeNull();
    expect(target.querySelector("details.credits")).toBeNull();
    expect(target.querySelector(".tidy-sections")?.textContent).toContain(
      "Already clean item",
    );
  } finally {
    unmount(component);
  }

  // When has_changes is true, turning tidy_notes off switches to original view.
  const target2 = document.createElement("div");
  document.body.append(target2);
  const component2 = mount(Reader, {
    target: target2,
    props: { row: summary("rel-2"), source },
  });
  try {
    await settle();
    expect(target2.querySelector("details.credits")).toBeTruthy();
    lib.prefs = {
      ...lib.prefs!,
      settings: { ...lib.prefs!.settings, tidy_notes: "off" },
    };
    flushSync();
    await settle();
    const toggle = target2.querySelector<HTMLButtonElement>(
      'button[role="switch"]',
    );
    expect(toggle?.getAttribute("aria-checked")).toBe("true");
    expect(target2.querySelector("details.credits")).toBeNull();
    expect(target2.querySelector(".prose")?.textContent).toContain(
      "New Contributors",
    );
  } finally {
    unmount(component2);
  }
});

it("shows a muted empty-note message with the Source link when tidy sections are empty", async () => {
  vi.mocked(commands.getRelease).mockResolvedValueOnce({
    status: "ok",
    data: {
      ...detail("rel-empty"),
      tidy: {
        title: "Bug fixes",
        sections: [],
        footer_markdown: null,
        credits_markdown: null,
        contributor_count: 0,
        partial_changes: null,
        has_changes: true,
      },
    },
  });
  const target = document.createElement("div");
  document.body.append(target);
  const component = mount(Reader, {
    target,
    props: { row: summary("rel-empty", "Bug fixes"), source },
  });
  try {
    await settle();
    const notice = target.querySelector(".empty-note");
    expect(notice?.textContent).toContain(
      "No details were published for this release.",
    );
    expect(notice?.querySelector("a")?.getAttribute("href")).toBe(
      "https://github.com/openai/codex/releases/tag/v1.2.0",
    );
    expect(target.querySelector(".prose")).toBeNull();

    // Switching to Show original still displays the publisher's exact text.
    target.querySelector<HTMLButtonElement>('button[role="switch"]')?.click();
    flushSync();
    await settle();
    expect(target.querySelector(".empty-note")).toBeNull();
    expect(target.querySelector(".prose")?.textContent).toContain(
      "Raw original change",
    );
  } finally {
    unmount(component);
  }
});

it("highlights version chip and product name in both feed list and reader header when search matches them", async () => {
  const grok: Source = {
    ...source,
    id: "grok-bot",
    name: "Grok Bot",
    vendor: "xAI",
  };
  const grokRow: ReleaseSummary = {
    ...summary("grok-1", "Read aloud", "Read aloud"),
    source_id: grok.id,
    version: "1.13.1",
    excerpt:
      "Read aloud mode added for v0.1.17-nightly and C++20; it's fast and it shows.",
  };
  const prevCatalog = lib.catalog;
  const prevPage = lib.feed.page;
  const prevRows = lib.feed.rows;
  lib.catalog = { categories: [], sources: [grok] };
  lib.feed.rows = [grokRow];
  lib.feed.page = {
    rows: [grokRow],
    next: null,
    bound: { filter: lib.filter, ceiling: "1" },
    total: 1,
    unread: 0,
  };
  vi.mocked(commands.getRelease).mockResolvedValue({
    status: "ok",
    data: {
      ...detail("grok-1"),
      release: {
        ...detail("grok-1").release,
        source_id: grok.id,
        version: "1.13.1",
        title: "Read aloud",
        body_markdown: "Read aloud mode added.",
      },
      tidy: {
        title: "Read aloud",
        sections: [
          makeSection({
            kind: "highlights",
            title: "Highlights",
            item_noun: "highlights",
            prose_markdown: "Read aloud mode added.",
          }),
        ],
        footer_markdown: null,
        credits_markdown: null,
        contributor_count: 0,
        partial_changes: null,
        has_changes: false,
      },
    },
  });

  const feedTarget = document.createElement("div");
  const readerTarget = document.createElement("div");
  document.body.append(feedTarget, readerTarget);
  const prevResizeObserver = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  const feedComp = mount(FeedList, { target: feedTarget });
  const readerComp = mount(Reader, {
    target: readerTarget,
    props: { row: grokRow, source: grok },
  });
  try {
    // Match on product name + version number (neither appears in text).
    lib.filter = { ...lib.filter, search: "grok bot 1.13.1" };
    flushSync();
    await settle();

    const feedRow = feedTarget.querySelector("#row-grok-1")!;
    expect(
      Array.from(feedRow.querySelectorAll("mark.search-hit")).map(
        (m) => m.textContent,
      ),
    ).toEqual(["Grok", "Bot", "1.13.1"]);

    const readerBar = readerTarget.querySelector(".bar")!;
    expect(
      Array.from(readerBar.querySelectorAll("mark.search-hit")).map(
        (m) => m.textContent,
      ),
    ).toEqual(["Grok", "Bot", "1.13.1"]);
    const byline = readerTarget.querySelector(".byline")!;
    expect(
      Array.from(byline.querySelectorAll("mark.search-hit")).map(
        (m) => m.textContent,
      ),
    ).toEqual(["Grok", "Bot"]);

    // Excerpt highlighting matches v-prefix, apostrophe word, and C++ without matching "it shows".
    lib.filter = { ...lib.filter, search: "0.1.17 it's c++" };
    flushSync();
    await settle();
    expect(
      Array.from(
        feedTarget.querySelectorAll("#row-grok-1 .excerpt mark.search-hit"),
      ).map((m) => m.textContent),
    ).toEqual(["v0.1.17", "C++", "it's"]);
  } finally {
    unmount(feedComp);
    unmount(readerComp);
    globalThis.ResizeObserver = prevResizeObserver;
    lib.catalog = prevCatalog;
    lib.feed.page = prevPage;
    lib.feed.rows = prevRows;
  }
});

it("links partial notes to the release without replacing the preview", async () => {
  const data = detail("partial");
  data.release.url = "https://github.com/pingdotgg/t3code/releases/tag/v0.1.17";
  data.tidy.partial_changes = 892;
  vi.mocked(commands.getRelease).mockResolvedValueOnce({ status: "ok", data });
  const target = document.createElement("div");
  const component = mount(Reader, { target, props: { row: summary(data.id), source } });
  try {
    await settle();
    expect(target.querySelector(".partial-notes")?.textContent).toContain("Partial notes · 892 changes available");
    const link = target.querySelector(".partial-notes a");
    expect(link).toBeInstanceOf(HTMLAnchorElement);
    expect(link?.textContent).toBe("Source");
    expect(link?.getAttribute("href")).toBe(data.release.url);
    expect(target.querySelector(".tidy-item")?.textContent).toContain("Tidied change item");
  } finally {
    await unmount(component);
  }
});
it("reveals only the matching tail for feed and reader search, retaining manual expansion", async () => {
  const data = detail("long");
  data.tidy.sections = (["full_changelog", "maintenance"] as const).map((kind) =>
    makeSection({
      kind,
      title: kind,
      items: Array.from({ length: 16 }, (_, i) => ({
        tags: [],
        markdown: kind === "full_changelog" && (i === 12 || i === 14)
          ? "needle change"
          : "Ordinary **change**",
      })),
    }),
  );
  vi.mocked(commands.getRelease).mockResolvedValueOnce({ status: "ok", data });
  const target = document.createElement("div");
  document.body.append(target);
  const scroll = vi.fn();
  const previous = HTMLElement.prototype.scrollIntoView;
  HTMLElement.prototype.scrollIntoView = scroll;
  const component = mount(Reader, { target, props: { row: summary(data.id), source } });
  try {
    await settle();
    const [changes, maintenance] = target.querySelectorAll<HTMLDetailsElement>(".tidy-collapsed");
    const first = changes.querySelector("strong");
    maintenance.open = true;
    maintenance.querySelector<HTMLButtonElement>(".show-all")!.click();
    await settle();
    expect(changes.querySelectorAll("li")).toHaveLength(10);
    lib.filter = { ...lib.filter, search: "needle" };
    await settle();
    expect(changes.open).toBe(true);
    expect(changes.querySelectorAll("li")).toHaveLength(13);
    expect(changes.querySelector("mark")?.textContent).toBe("needle");
    expect(scroll.mock.instances.at(-1)).toBe(changes.querySelector("mark"));
    lib.filter = { ...lib.filter, search: null };
    await settle();
    expect(changes.open).toBe(false);
    expect(changes.querySelectorAll("li")).toHaveLength(10);
    expect(maintenance.open).toBe(true);
    expect(maintenance.querySelectorAll("li")).toHaveLength(16);
    await component.findText(true, false);
    const input = target.querySelector("input")!;
    input.value = "needle";
    input.dispatchEvent(new Event("input"));
    await tick();
    await component.findText(false, false);
    await settle();
    expect(changes.open).toBe(true);
    expect(changes.querySelectorAll("li")).toHaveLength(13);
    expect(window.getSelection()?.toString()).toBe("needle");
    await component.findText(false, false);
    await settle();
    expect(changes.querySelectorAll("li")).toHaveLength(15);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await settle();
    expect(changes.open).toBe(false);
    expect(changes.querySelectorAll("li")).toHaveLength(10);
    expect(changes.querySelector("strong")).toBe(first);
  } finally {
    HTMLElement.prototype.scrollIntoView = previous;
    await unmount(component);
  }
});

it("stops revealing the tail once a fenced hit is mounted", async () => {
  const data = detail("fenced");
  data.tidy.sections = [
    makeSection({
      kind: "full_changelog",
      title: "full_changelog",
      items: Array.from({ length: 16 }, (_, i) => ({
        tags: [],
        markdown: i === 12 ? "Run:\n\n```sh\nneedle --flag\n```" : "Ordinary change",
      })),
    }),
  ];
  vi.mocked(commands.getRelease).mockResolvedValueOnce({ status: "ok", data });
  const target = document.createElement("div");
  document.body.append(target);
  const previous = HTMLElement.prototype.scrollIntoView;
  HTMLElement.prototype.scrollIntoView = vi.fn();
  const component = mount(Reader, { target, props: { row: summary(data.id), source } });
  try {
    await settle();
    const changes = target.querySelector<HTMLDetailsElement>(".tidy-collapsed")!;
    lib.filter = { ...lib.filter, search: "needle" };
    await settle();
    await settle();
    expect(changes.querySelectorAll("li")).toHaveLength(13);
  } finally {
    HTMLElement.prototype.scrollIntoView = previous;
    lib.filter = { ...lib.filter, search: null };
    await unmount(component);
  }
});

it("explains an empty Unread view and offers all releases", async () => {
  lib.filter = { ...lib.filter, unread_only: true };
  vi.stubGlobal("ResizeObserver", class {
    observe() {}
    unobserve() {}
    disconnect() {}
  });
  const target = document.createElement("div");
  const component = mount(FeedList, { target });
  try {
    flushSync();
    expect(target.textContent).toContain("You’re all caught up");
    expect(target.textContent).toContain("New releases will appear here.");
    expect(target.textContent).toContain("Show all releases");
  } finally {
    await unmount(component);
    vi.unstubAllGlobals();
  }
});

async function openReader(data: ReleaseDetail, row = summary(data.id)) {
  vi.mocked(commands.getRelease).mockResolvedValue({ status: "ok", data });
  const target = document.createElement("div");
  document.body.append(target);
  const scroll = vi.fn();
  HTMLElement.prototype.scrollIntoView = scroll;
  lib.feed.page = {
    rows: [row],
    next: null,
    bound: { filter: lib.filter, ceiling: "1" },
    total: 1,
    unread: 0,
  };
  const shown = lib.feed.rows[0];
  const component = mount(Reader, { target, props: { row: shown, source } });
  await settle();
  async function find(value: string) {
    await component.findText(true, false);
    const input = target.querySelector("input")!;
    input.value = value;
    input.dispatchEvent(new Event("input"));
    await tick();
    await component.findText(false, false);
    await settle();
  }
  return { target, scroll, component, find, row: shown };
}
function items(markdown: string[]) {
  const data = detail("items");
  data.tidy.sections = [
    makeSection({
      kind: "fixed",
      title: "Fixed",
      items: markdown.map((text) => ({ tags: [], markdown: text })),
    }),
  ];
  return data;
}

it("finds a phrase across formatting, search marks and line breaks, and counts matches", async () => {
  const filler = Array.from({ length: 10 }, () => "Ordinary");
  const view = await openReader(
    items(["A **memory** leak", "Memory\nleak", "memory", "leak", ...filler, "Big [memory](https://example.org/x) leak"]),
  );
  try {
    lib.filter = { ...lib.filter, search: "memory" };
    await settle();
    const before = document.createElement("button");
    document.body.append(before);
    before.focus();
    await view.find("memory leak");
    const status = view.target.querySelector(".line [role=status]")!;
    expect(status.textContent).toBe("1 of 3");
    expect(window.getSelection()?.toString()).toBe("memory leak");
    await view.component.findText(false, true);
    await settle();
    expect(status.textContent).toBe("3 of 3");
    expect(window.getSelection()?.toString()).toBe("memory leak");
    await view.find("nowhere");
    expect(status.textContent).toBe("No matches");
    view.target
      .querySelector("input")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(document.activeElement).toBe(before);
  } finally {
    lib.filter = { ...lib.filter, search: null };
    await unmount(view.component);
  }
});

it("does not jump back to the first match when a section is expanded", async () => {
  const view = await openReader(
    items(["needle", ...Array.from({ length: 14 }, () => "Ordinary")]),
  );
  try {
    lib.filter = { ...lib.filter, search: "needle" };
    await settle();
    expect(view.scroll).toHaveBeenCalledTimes(1);
    view.target.querySelector<HTMLButtonElement>(".show-all")!.click();
    await settle();
    expect(view.target.querySelectorAll(".tidy-item")).toHaveLength(15);
    expect(view.scroll).toHaveBeenCalledTimes(1);
  } finally {
    lib.filter = { ...lib.filter, search: null };
    await unmount(view.component);
  }
});

it("shows what a check added to the open note, and keeps an unchanged one", async () => {
  const first = items(["First post"]);
  first.tidy.footer_markdown = "One post";
  const view = await openReader(first);
  try {
    const item = view.target.querySelector("li");
    view.row.fetched_at = "2026-12-19T13:00:00Z";
    await settle();
    expect(view.target.querySelector("li")).toBe(item);
    const grown = items(["First post", "Second post"]);
    grown.release.content_hash = "grown";
    grown.tidy.footer_markdown = "Two posts";
    vi.mocked(commands.getRelease).mockResolvedValue({ status: "ok", data: grown });
    view.row.fetched_at = "2026-12-19T14:00:00Z";
    await settle();
    expect(view.target.textContent).toContain("Second post");
    expect(view.target.querySelector(".tidy-footer")?.textContent).toContain("Two posts");

    // The same in Show original, with a search active.
    view.target.querySelector<HTMLButtonElement>("[role=switch]")!.click();
    lib.filter = { ...lib.filter, search: "original" };
    await settle();
    const again = structuredClone(grown);
    again.release.content_hash = "again";
    again.release.body_markdown = "Another original change";
    vi.mocked(commands.getRelease).mockResolvedValue({ status: "ok", data: again });
    view.row.fetched_at = "2026-12-19T15:00:00Z";
    await settle();
    expect(view.target.querySelector(".prose")?.textContent).toContain("Another");
    expect(view.target.querySelector(".prose mark")).toBeTruthy();
  } finally {
    lib.filter = { ...lib.filter, search: null };
    await unmount(view.component);
  }
});

it("opens the address it shows, with that address's provenance", async () => {
  const custom = items(["Post"]);
  custom.official = false;
  custom.release.url = "https://custom.example/post";
  const view = await openReader(custom, { ...summary("items"), official: false });
  const open = vi.spyOn(lib, "openNoteLink").mockImplementation(() => {});
  const source = view.target.querySelector<HTMLButtonElement>("button.outline")!;
  try {
    const item = view.target.querySelector("li");
    const restored = structuredClone(custom);
    restored.official = true;
    restored.release.url = "https://official.example/post";
    let reply!: () => void;
    vi.mocked(commands.getRelease).mockReturnValue(
      new Promise((resolve) => {
        reply = () => resolve({ status: "ok", data: restored });
      }),
    );
    Object.assign(view.row, { official: true, fetched_at: "2026-12-19T13:00:00Z" });
    await settle();
    source.click();
    expect(open).toHaveBeenLastCalledWith("https://custom.example/post", false);
    expect(view.component.linksOfficial()).toBe(false);

    reply();
    await settle();
    source.click();
    expect(open).toHaveBeenLastCalledWith("https://official.example/post", true);
    expect(view.component.linksOfficial()).toBe(true);
    expect(view.target.querySelector("li")).toBe(item);

    // Editing the source changes the provenance without a new check.
    vi.mocked(commands.getRelease).mockResolvedValue({
      status: "ok",
      data: { ...restored, official: false },
    });
    view.row.official = false;
    await settle();
    source.click();
    expect(open).toHaveBeenLastCalledWith("https://official.example/post", false);
    expect(view.target.querySelector("li")).toBe(item);
  } finally {
    await unmount(view.component);
  }
});

it("keeps the provenance of the links on screen until the refreshed note is rendered", async () => {
  const custom = items(["[Old link](https://custom.example/old)"]);
  custom.official = false;
  const view = await openReader(custom, { ...summary("items"), official: false });
  const open = vi.spyOn(lib, "openNoteLink").mockImplementation(() => {});
  const seen: [string | null, boolean][] = [];
  view.target.addEventListener("click", (event) => {
    const link = event.target instanceof Element && event.target.closest(".tidy-item a");
    if (!link) return;
    event.preventDefault();
    seen.push([link.textContent, view.component.linksOfficial()]);
  });
  const click = () => view.target.querySelector<HTMLAnchorElement>(".tidy-item a")!.click();
  try {
    let finish!: (html: string) => void;
    vi.mocked(highlight).mockClear();
    vi.mocked(highlight).mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const official = items([
      "[New link](https://official.example/new)\n\n```js\nrun()\n```",
    ]);
    official.release.content_hash = "official";
    official.release.url = "https://official.example/post";
    vi.mocked(commands.getRelease).mockResolvedValue({ status: "ok", data: official });
    Object.assign(view.row, { official: true, fetched_at: "2026-12-19T13:00:00Z" });
    await settle();
    // The reply has arrived, but its text is still being highlighted.
    await vi.waitFor(() => expect(highlight).toHaveBeenCalled());
    view.target.querySelector<HTMLButtonElement>("button.outline")!.click();
    expect(open).toHaveBeenLastCalledWith("https://official.example/post", true);
    click();
    expect(seen).toEqual([["Old link", false]]);

    finish("<pre><code>run()</code></pre>");
    await settle();
    click();
    expect(seen.at(-1)).toEqual(["New link", true]);
  } finally {
    await unmount(view.component);
  }
});

it("does not mark a changed note read until its new text is on screen", async () => {
  const read = vi
    .spyOn(commands, "setReleaseRead")
    .mockResolvedValue({ status: "ok", data: null });
  lib.focused = true;
  const view = await openReader(items(["Old post"]));
  try {
    const grown = items(["New post\n\n```js\nrun()\n```"]);
    grown.release.content_hash = "grown";
    let reply!: () => void;
    vi.mocked(commands.getRelease).mockReturnValue(
      new Promise((resolve) => {
        reply = () => resolve({ status: "ok", data: grown });
      }),
    );
    let finish!: (html: string) => void;
    vi.mocked(highlight).mockClear();
    vi.mocked(highlight).mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    lib.prefs!.dwell_ms = 0;
    Object.assign(view.row, { read_at: null, fetched_at: "2026-12-19T13:00:00Z" });
    await settle();
    expect(view.target.textContent).toContain("Old post");
    expect(read).not.toHaveBeenCalled();

    // The reply has arrived, but its text is still being highlighted.
    reply();
    await vi.waitFor(() => expect(highlight).toHaveBeenCalled());
    await settle();
    expect(view.target.textContent).toContain("Old post");
    expect(read).not.toHaveBeenCalled();

    finish("<pre><code>run()</code></pre>");
    await settle();
    expect(view.target.textContent).toContain("New post");
    expect(read).toHaveBeenCalledOnce();

    // A check that changes nothing only waits for the reply.
    Object.assign(view.row, { read_at: null, fetched_at: "2026-12-19T14:00:00Z" });
    reply();
    await settle();
    expect(read).toHaveBeenCalledTimes(2);
  } finally {
    await unmount(view.component);
  }
});

it("does not mark a note read behind the external link dialog", async () => {
  const read = vi
    .spyOn(commands, "setReleaseRead")
    .mockResolvedValue({ status: "ok", data: null });
  lib.prefs!.dwell_ms = 0;
  lib.focused = true;
  lib.pendingLink = {
    confirm: true,
    reason: "custom",
    domain: "x.org",
    shownDomain: null,
    href: "https://x.org",
  };
  const view = await openReader(items(["Post"]), { ...summary("items"), read_at: null });
  try {
    expect(read).not.toHaveBeenCalled();
    lib.pendingLink = null;
    await settle();
    expect(read).toHaveBeenCalledOnce();
  } finally {
    lib.pendingLink = null;
    await unmount(view.component);
  }
});

it("badges a note by where it came from, not by its source's current address", async () => {
  lib.catalog = { categories: [], sources: [source] };
  const open = vi.spyOn(lib, "openNoteLink").mockImplementation(() => {});
  for (const official of [true, false]) {
    vi.mocked(commands.getRelease).mockResolvedValue({
      status: "ok",
      data: { ...detail("custom-note"), official },
    });
    const target = document.createElement("div");
    const row = { ...summary("custom-note"), official };
    const component = mount(Reader, { target, props: { row, source } });
    try {
      await settle();
      const badge = target.querySelector(".byline .badge");
      expect(badge?.getAttribute("title")).toBe(official ? "Official" : "Custom");
      target
        .querySelector<HTMLButtonElement>(
          `[title="${official ? "Open official page" : "Open source page"}"]`,
        )!
        .click();
      expect(open).toHaveBeenLastCalledWith(expect.any(String), official);
    } finally {
      await unmount(component);
    }
  }
});

it("shows the published text of a note too large to format, and still finds words in it", async () => {
  const image = "![](https://a.example/b.png) ";
  // Each item is small. Together they are too much.
  const data = items(Array.from({ length: 30 }, () => image.repeat(150)));
  data.release.body_markdown = "Published **needle** text";
  const view = await openReader(data);
  try {
    // The ten items on show fit, but not all thirty.
    expect(view.target.querySelectorAll("a.media")).toHaveLength(1500);
    view.target.querySelector<HTMLButtonElement>(".show-all")!.click();
    await vi.waitFor(() => expect(view.target.querySelector(".plain-notice")).toBeTruthy());
    expect(view.target.querySelector(".tidy-sections, a.media")).toBeNull();
    expect(view.target.querySelector(".plain-text")?.textContent).toBe("Published **needle** text");
    await view.find("needle");
    expect(view.target.querySelector(".line [role=status]")?.textContent).toBe("1 of 1");
    expect(window.getSelection()?.toString()).toBe("needle");
    await view.find("too large");
    expect(view.target.querySelector(".line [role=status]")?.textContent).toBe("No matches");

    const small = items(["Small **note**"]);
    small.release.content_hash = "small";
    vi.mocked(commands.getRelease).mockResolvedValue({ status: "ok", data: small });
    view.row.fetched_at = "2026-12-19T13:00:00Z";
    await settle();
    expect(view.target.querySelector(".plain-notice")).toBeNull();
    expect(view.target.querySelector(".tidy-item strong")?.textContent).toBe("note");
  } finally {
    await unmount(view.component);
  }
});
