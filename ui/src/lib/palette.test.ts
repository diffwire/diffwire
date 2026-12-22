import { expect, it, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import { all, library } from "./state.svelte";
import { commands } from "./bindings";
import { paletteViewName } from "./actions";
import Palette from "./Palette.svelte";

it("formats view names for palette actions", () => {
  expect(paletteViewName("All releases", all)).toBe("all releases");
  expect(
    paletteViewName("Unread", { ...all, unread_only: true }),
  ).toBe("unread");
  expect(
    paletteViewName("AI", { ...all, category_id: "ai" }),
  ).toBe("AI");
  expect(
    paletteViewName("Claude Code", { ...all, source_id: "claude-code" }),
  ).toBe("Claude Code");
});

it("renders keycap footer without view label, view-scoped actions, and all-sources release group", async () => {
  vi.useFakeTimers();
  const prevCatalog = library.catalog;
  const prevFilter = library.filter;
  const prevModal = library.modal;
  const date = "2026-12-19T00:00:00Z";
  const feedSpy = vi.spyOn(commands, "feed").mockResolvedValue({
    status: "ok",
    data: {
      rows: [
        {
          id: "r1",
          source_id: "claude-code",
          external_id: "1",
          version: "1.1.0",
          channel: "stable",
          title: "Agent plugins 1.1.0",
          display_title: "Agent plugins 1.1.0",
          published_at: date,
          published_at_estimated: false,
          published_time_known: true,
          official: true,
          first_seen_at: date,
          fetched_at: date,
          read_at: null,
          excerpt: "",
        },
      ],
      next: null,
      bound: { filter: { ...all, search: "plugins" }, ceiling: "1" },
      total: 1,
      unread: 1,
    },
  });
  const target = document.createElement("div");
  document.body.append(target);
  try {
    library.catalog = {
      categories: [
        { id: "ai", label: "AI", parent: null, sort_order: 10, followed: true },
      ],
      sources: [
        {
          id: "claude-code",
          name: "Claude Code",
          vendor: "Anthropic",
          official: true,
          official_web_url: "https://github.com/anthropics/claude-code/releases",
          followed: true,
          categories: ["ai"],
          adapter: "github_releases",
          url: null,
          repo: "anthropics/claude-code",
          selectors: null,
          product_filter: null,
          refresh_minutes: null,
        },
      ],
    };
    library.filter = { ...all, category_id: "ai" };
    library.modal = "palette";

    const component = mount(Palette, { target, props: { light: false } });
    flushSync();

    const content = document.querySelector(".dialog.palette")!;
    const options = Array.from(content.querySelectorAll('[role="option"]')).map(
      (node) => node.textContent?.replace(/\s+/g, " ").trim(),
    );
    expect(options.some((text) => text?.startsWith("Refresh AI"))).toBe(true);
    expect(
      options.some((text) => text?.startsWith("Mark all in AI as read")),
    ).toBe(true);
    expect(
      options.some((text) => text?.startsWith("Keyboard shortcuts")),
    ).toBe(true);

    const footer = content.querySelector(".palette-footer")!;
    const kbds = Array.from(footer.querySelectorAll("kbd")).map((k) =>
      k.textContent?.trim(),
    );
    expect(kbds).toEqual(["↑", "↓", "↵ Enter", "Esc"]);
    expect(footer.textContent).not.toContain("AI");

    // Switching to a source updates view-scoped action labels.
    library.filter = { ...all, source_id: "claude-code" };
    flushSync();
    const sourceOptions = Array.from(
      content.querySelectorAll('[role="option"]'),
    ).map((node) => node.textContent?.replace(/\s+/g, " ").trim());
    expect(
      sourceOptions.some((text) => text?.startsWith("Refresh Claude Code")),
    ).toBe(true);
    expect(
      sourceOptions.some((text) =>
        text?.startsWith("Mark all in Claude Code as read"),
      ),
    ).toBe(true);

    // Release results group is labeled "Releases · all sources".
    const input = content.querySelector<HTMLInputElement>('input[role="combobox"]')!;
    input.value = "plugins";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    await vi.advanceTimersByTimeAsync(200);
    flushSync();
    const headings = Array.from(content.querySelectorAll("h3")).map((h) =>
      h.textContent?.trim(),
    );
    expect(headings).toContain("Releases · all sources");

    unmount(component);
  } finally {
    library.modal = prevModal;
    library.filter = prevFilter;
    library.catalog = prevCatalog;
    feedSpy.mockRestore();
    target.remove();
    vi.useRealTimers();
  }
});
