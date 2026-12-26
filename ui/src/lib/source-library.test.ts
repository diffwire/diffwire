import { flushSync, mount, unmount } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import SourceLibrary from "./SourceLibrary.svelte";
import { library as lib } from "./state.svelte";
import {
  commands,
  type Source_Serialize as Source,
} from "./bindings";

function ghSource(index: number, starter = false): Source {
  return {
    id: `gh-${index}`,
    name: `Tool ${index}`,
    vendor: `Vendor ${index}`,
    official: true,
    starter,
    official_web_url: `https://github.com/org/tool-${index}/releases`,
    followed: true,
    categories: ["ai-coding-tools"],
    adapter: "github_releases",
    url: null,
    repo: `org/tool-${index}`,
    selectors: null,
    product_filter: null,
    refresh_minutes: null,
  };
}

describe("SourceLibrary", () => {
  const mounted: Record<string, unknown>[] = [];

  afterEach(() => {
    while (mounted.length) unmount(mounted.pop()!);
    document.body.innerHTML = "";
    vi.restoreAllMocks();
  });

  it("pre-ticks starter sources, warns above 12 GitHub sources, and supports Skip", async () => {
    const sources = Array.from({ length: 14 }, (_, i) =>
      ghSource(i + 1, i < 2),
    );
    lib.sourceLibrary = {
      categories: [
        { id: "ai", label: "AI", parent: null, sort_order: 10, followed: true },
        {
          id: "ai-coding-tools",
          label: "Coding tools",
          parent: "ai",
          sort_order: 20,
          followed: true,
        },
      ],
      sources,
    };
    lib.catalog = { categories: [], sources: [] };
    lib.prefs = {
      dwell_ms: 1500,
      onboarding_complete: false,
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

    const addSpy = vi
      .spyOn(lib, "addFromLibrary")
      .mockResolvedValue(undefined);

    const target = document.createElement("div");
    document.body.append(target);
    mounted.push(mount(SourceLibrary, { target, props: { mode: "onboarding" } }));
    flushSync();

    const boxes = Array.from(
      target.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    expect(boxes).toHaveLength(14);
    expect(boxes.filter((b) => b.checked)).toHaveLength(2);
    expect(target.querySelector(".library-warning")).toBeNull();

    // 12 GitHub sources are fine, and one more shows the warning.
    for (const box of boxes.slice(2, 12)) box.click();
    flushSync();
    expect(target.querySelector(".library-warning")).toBeNull();
    boxes[12].click();
    flushSync();
    expect(target.querySelector(".library-warning")?.textContent).toContain(
      "60 requests/hour",
    );

    // Click Skip -> adds the starter set with completeOnboarding=true
    const skip = Array.from(target.querySelectorAll("button")).find(
      (btn) => btn.textContent?.trim() === "Skip",
    )!;
    skip.click();
    await vi.waitFor(() => expect(addSpy).toHaveBeenCalledTimes(1));
    expect(addSpy).toHaveBeenCalledWith(["gh-1", "gh-2"], [], true);
  });

  it("shows Paste a link preview and opens Advanced prefilled on No feed found", async () => {
    lib.sourceLibrary = { categories: [], sources: [] };
    lib.catalog = { categories: [], sources: [] };

    const discoverSpy = vi
      .spyOn(commands, "discoverSource")
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          kind: "no_feed",
          url: "https://example.org/notes",
          message: "No feed found at this URL.",
        },
      });
    const onAdvanced = vi.fn();

    const target = document.createElement("div");
    document.body.append(target);
    mounted.push(
      mount(SourceLibrary, {
        target,
        props: { mode: "add", onAdvanced },
      }),
    );
    flushSync();

    const input = target.querySelector<HTMLInputElement>(
      'input[aria-label="Paste a link"]',
    )!;
    input.value = "https://example.org/notes";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    target
      .querySelector("form.paste-link")!
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

    await vi.waitFor(() =>
      expect(target.textContent).toContain("No feed found"),
    );
    expect(discoverSpy).toHaveBeenCalledWith("https://example.org/notes");

    const advBtn = Array.from(target.querySelectorAll("button")).find((btn) =>
      btn.textContent?.includes("Open Advanced form"),
    )!;
    advBtn.click();
    expect(onAdvanced).toHaveBeenCalledWith("https://example.org/notes");

    input.value = "https://example.org/other";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(target.querySelector(".discover-card")).toBeNull();
  });

  it("only includes a pending repository once across separate discoveries", async () => {
    lib.sourceLibrary = { categories: [], sources: [] };
    lib.catalog = { categories: [], sources: [] };
    const target = document.createElement("div");
    document.body.append(target);
    mounted.push(mount(SourceLibrary, { target, props: { mode: "add" } }));
    const discover = vi.spyOn(commands, "discoverSource");
    const input = target.querySelector<HTMLInputElement>('input[aria-label="Paste a link"]')!;
    for (const id of ["first", "second"]) {
      discover.mockResolvedValueOnce({
        status: "ok",
        data: {
          kind: "found",
          source: { ...ghSource(1), id, official: false },
          library_id: null,
          entries: [],
        },
      });
      input.value = "https://github.com/org/tool-1";
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
      target.querySelector("form")!.dispatchEvent(new Event("submit"));
      await vi.waitFor(() => expect(target.querySelector(".discover-card")).toBeTruthy());
      if (id === "first") {
        target.querySelector<HTMLButtonElement>(".discover-card button.active")!.click();
        flushSync();
      }
    }
    expect(target.querySelector(".discover-card")?.textContent).toContain("Already added");
  });

  it("shows Already following <name> when a pasted link matches an existing source", async () => {
    lib.sourceLibrary = { categories: [], sources: [] };
    lib.catalog = { categories: [], sources: [] };

    vi.spyOn(commands, "discoverSource").mockResolvedValueOnce({
      status: "ok",
      data: {
        kind: "already_following",
        source_id: "claude-code",
        name: "Claude Code",
      },
    });

    const target = document.createElement("div");
    document.body.append(target);
    mounted.push(mount(SourceLibrary, { target, props: { mode: "add" } }));
    flushSync();

    const input = target.querySelector<HTMLInputElement>(
      'input[aria-label="Paste a link"]',
    )!;
    input.value = "https://github.com/anthropics/claude-code";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    target
      .querySelector("form.paste-link")!
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));

    await vi.waitFor(() =>
      expect(target.textContent).toContain("Already following Claude Code"),
    );
    const buttons = Array.from(target.querySelectorAll(".discover-card button"));
    expect(
      buttons.some((btn) => /Select|Include|Add/.test(btn.textContent ?? "")),
    ).toBe(false);
  });
});
