import type {
  Catalog_Serialize as Catalog,
  Category_Serialize as Category,
  Source_Serialize as Source,
} from "./bindings";
import { ancestors } from "./catalog";

/**
 * Unauthenticated GitHub allows 60 requests/hour. Above this many sources, checks are
 * paced well below every 15 minutes and first downloads can use up the hour.
 */
export const GITHUB_WARN_THRESHOLD = 12;

export function countGitHubSources(
  sources: Pick<Source, "adapter">[],
): number {
  return sources.filter(
    ({ adapter }) =>
      adapter === "github_releases" || adapter === "github_dir_changelogs",
  ).length;
}

export function starterSourceIds(library: Catalog): string[] {
  return library.sources
    .filter((source) => source.starter)
    .map((source) => source.id);
}

function categoryHeading(category: Category, byId: Map<string, Category>) {
  return [category.id, ...ancestors(category, byId)]
    .reverse()
    .map((id) => byId.get(id)?.label)
    .join(" · ");
}

/** Every library source has exactly one category. */
export function groupLibrarySources(library: Catalog, query: string) {
  const needle = query.trim().toLowerCase();
  const byId = new Map(library.categories.map((cat) => [cat.id, cat]));
  return [...library.categories]
    .sort((a, b) => a.sort_order - b.sort_order || a.id.localeCompare(b.id))
    .map((cat) => {
      const heading = categoryHeading(cat, byId);
      const sources = library.sources.filter(
        ({ name, vendor, categories }) =>
          categories[0] === cat.id &&
          `${name} ${vendor} ${heading}`.toLowerCase().includes(needle),
      );
      return { id: cat.id, heading, sources };
    })
    .filter(({ sources }) => sources.length);
}
