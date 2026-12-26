import type {
  Source_Serialize as Source,
  Category_Serialize as Category,
} from "./bindings";
export type RecordItem = Source | Category;
export function isSource(item: RecordItem): item is Source {
  return "name" in item;
}
export function newSource(url = ""): Source {
  return {
    id: crypto.randomUUID(),
    name: "",
    vendor: "",
    official: false,
    official_web_url: url,
    followed: true,
    categories: [],
    adapter: "rss_atom",
    url,
    repo: null,
    selectors: null,
    product_filter: null,
    refresh_minutes: null,
  };
}
export function save(item: RecordItem) {
  return isSource(item)
    ? { kind: "Source" as const, source: item }
    : { kind: "Category" as const, category: item };
}
export function label(item: RecordItem) {
  return isSource(item) ? item.name : item.label;
}
export function ancestors(category: Category, map: Map<string, Category>) {
  const result: string[] = [];
  let parent = category.parent;
  while (parent) {
    result.push(parent);
    parent = map.get(parent)?.parent ?? null;
  }
  return result;
}
