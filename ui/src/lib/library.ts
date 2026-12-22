import type {
  Catalog_Serialize as Catalog,
  Category_Serialize as Category,
  Source_Serialize as Source,
} from "./bindings";

/**
 * Unauthenticated GitHub allows 60 requests/hour. Above this many sources, checks are
 * paced well below every 15 minutes and first downloads can use up the hour.
 */
export const GITHUB_WARN_THRESHOLD = 12;

export function isGitHubSource(source: Pick<Source, "adapter">): boolean {
  return (
    source.adapter === "github_releases" ||
    source.adapter === "github_dir_changelogs"
  );
}

export function countGitHubSources(
  sources: Iterable<Pick<Source, "adapter">>,
): number {
  let count = 0;
  for (const source of sources) {
    if (isGitHubSource(source)) count++;
  }
  return count;
}

export function starterSourceIds(library: Catalog): string[] {
  return library.sources
    .filter((source) => source.starter)
    .map((source) => source.id);
}

export function categoryHeading(
  category: Category,
  byId: Map<string, Category>,
): string {
  const parts: string[] = [];
  const seen = new Set<string>();
  let current: Category | undefined = category;
  while (current && !seen.has(current.id)) {
    seen.add(current.id);
    parts.unshift(current.label);
    current = current.parent ? byId.get(current.parent) : undefined;
  }
  return parts.join(" · ");
}

export type LibraryGroup = {
  id: string;
  heading: string;
  sources: Source[];
};

export function groupLibrarySources(
  library: Catalog,
  query: string,
): LibraryGroup[] {
  const needle = query.trim().toLowerCase();
  const byId = new Map(library.categories.map((cat) => [cat.id, cat]));
  const ordered = [...library.categories].sort(
    (a, b) => a.sort_order - b.sort_order || a.id.localeCompare(b.id),
  );
  const buckets = new Map<string, Source[]>();
  const uncategorized: Source[] = [];

  for (const source of library.sources) {
    const primary = source.categories[0];
    const cat = primary ? byId.get(primary) : undefined;
    const heading = cat ? categoryHeading(cat, byId) : "Other";
    if (needle) {
      const hay = `${source.name} ${source.vendor} ${heading}`.toLowerCase();
      if (!hay.includes(needle)) continue;
    }
    if (primary && byId.has(primary)) {
      const list = buckets.get(primary) ?? [];
      list.push(source);
      buckets.set(primary, list);
    } else {
      uncategorized.push(source);
    }
  }

  const groups: LibraryGroup[] = [];
  for (const cat of ordered) {
    const sources = buckets.get(cat.id);
    if (!sources?.length) continue;
    groups.push({
      id: cat.id,
      heading: categoryHeading(cat, byId),
      sources,
    });
  }
  if (uncategorized.length) {
    groups.push({ id: "other", heading: "Other", sources: uncategorized });
  }
  return groups;
}
