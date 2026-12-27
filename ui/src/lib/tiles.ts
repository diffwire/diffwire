import type { Source_Serialize as Source } from "./bindings";

const palette = [
  "#ffab83",
  "#87caff",
  "#afa2ff",
  "#76ddd6",
  "#ff9ed6",
  "#76daba",
  "#ffcf79",
  "#c1cad9",
  "#bde88a",
];

type Tile = { label: string; color: string };

export function productTiles(sources: readonly Pick<Source, "id" | "name">[]) {
  // Allocate once for the whole catalog, independent of filters or display order.
  const groups = new Map<string, { id: string; suffix: string[] }[]>();
  const ordered = [...sources].sort((left, right) =>
    left.id < right.id ? -1 : left.id > right.id ? 1 : 0,
  );
  for (const { id, name } of ordered) {
    const [first, second] = name.trim().toUpperCase().split(/\s+(?:[^\p{L}\p{N}\s]+\s+)*/u);
    const initials = Array.from(first)[0] + (Array.from(second ?? "")[0] ?? "");
    const group = groups.get(initials) ?? [];
    group.push({ id, suffix: Array.from(second ?? first).slice(1) });
    groups.set(initials, group);
  }

  // Keep unambiguous initials. For collisions try the next distinguishing
  // letter in the second word (or the only one), then a compact serial for
  // identical names.
  const used = new Set(groups.keys());
  const tiles = new Map<string, Tile>();
  let serial = 0;
  for (const [initials, group] of groups) {
    const prefix = Array.from(initials)[0];
    for (const { id, suffix } of group) {
      let label = initials;
      if (group.length > 1) {
        const letter = suffix.find((char) => !used.has(prefix + char));
        if (letter) label = prefix + letter;
        else {
          do {
            label = (++serial).toString(36).toUpperCase().padStart(2, "0");
          } while (used.has(label));
        }
        used.add(label);
      }
      tiles.set(id, { label, color: palette[tiles.size % palette.length] });
    }
  }
  return tiles;
}
