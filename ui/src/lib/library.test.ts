// @vitest-environment node
import { expect, it } from "vitest";
import {
  GITHUB_WARN_THRESHOLD,
  countGitHubSources,
  groupLibrarySources,
  starterSourceIds,
} from "./library";
import type {
  Catalog_Serialize as Catalog,
  Source_Serialize as Source,
} from "./bindings";

function makeSource(
  id: string,
  name: string,
  vendor: string,
  category: string,
  adapter: Source["adapter"] = "rss_atom",
  starter = false,
): Source {
  return {
    id,
    name,
    vendor,
    official: true,
    starter,
    official_web_url: "https://example.org",
    followed: true,
    categories: [category],
    adapter,
    url: adapter === "github_releases" ? null : "https://example.org/rss",
    repo: adapter === "github_releases" ? "org/repo" : null,
    selectors: null,
    product_filter: null,
    refresh_minutes: null,
  };
}

const sampleLibrary: Catalog = {
  categories: [
    { id: "ai", label: "AI", parent: null, sort_order: 10, followed: true },
    {
      id: "ai-coding-tools",
      label: "Coding tools",
      parent: "ai",
      sort_order: 20,
      followed: true,
    },
    {
      id: "developer-tools",
      label: "Developer tools",
      parent: null,
      sort_order: 60,
      followed: true,
    },
  ],
  sources: [
    makeSource(
      "claude-code",
      "Claude Code",
      "Anthropic",
      "ai-coding-tools",
      "github_releases",
      true,
    ),
    makeSource(
      "grok-build",
      "Grok Build",
      "xAI",
      "ai-coding-tools",
      "html_scraper",
      true,
    ),
    makeSource(
      "vscode",
      "VS Code",
      "Microsoft",
      "developer-tools",
      "rss_atom",
      false,
    ),
  ],
};

it("groups library sources by category hierarchy and filters by name, vendor, or category", () => {
  const all = groupLibrarySources(sampleLibrary, "");
  expect(all.map((g) => g.heading)).toEqual([
    "AI · Coding tools",
    "Developer tools",
  ]);
  expect(all[0].sources.map((s) => s.id)).toEqual([
    "claude-code",
    "grok-build",
  ]);

  expect(
    groupLibrarySources(sampleLibrary, "microsoft").flatMap((g) =>
      g.sources.map((s) => s.id),
    ),
  ).toEqual(["vscode"]);
  expect(
    groupLibrarySources(sampleLibrary, "developer").flatMap((g) =>
      g.sources.map((s) => s.id),
    ),
  ).toEqual(["vscode"]);
});

it("counts GitHub API sources and extracts starter IDs", () => {
  expect(GITHUB_WARN_THRESHOLD).toBe(12);
  expect(countGitHubSources(sampleLibrary.sources)).toBe(1);
  expect(starterSourceIds(sampleLibrary)).toEqual(["claude-code", "grok-build"]);
});
