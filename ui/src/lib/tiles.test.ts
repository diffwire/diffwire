// @vitest-environment node
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import { productTiles } from "./tiles";

const seed = readFileSync(
  resolve(process.cwd(), "../crates/core/assets/sources.toml"),
  "utf8",
);

it("gives all bundled library sources distinct labels across the palette", () => {
  // Read the library file only in this test. Runtime metadata comes from SQLite/IPC.
  const sources = seed
    .split("[[sources]]")
    .slice(1)
    .map((section) => ({
      id: section.match(/^id = "([^"]+)"/m)![1],
      name: section.match(/^name = "([^"]+)"/m)![1],
    }));
  expect(sources).toHaveLength(38);
  const tiles = productTiles(sources);
  expect(new Set(Array.from(tiles.values(), (tile) => tile.label)).size).toBe(
    sources.length,
  );
  expect(new Set(Array.from(tiles.values(), (tile) => tile.color)).size).toBe(
    9,
  );
  expect(productTiles(sources.reverse())).toEqual(tiles);
});

it("skips punctuation between words", () => {
  expect(productTiles([{ id: "a", name: "Alibaba / Qwen" }]).get("a")!.label).toBe("AQ");
});

it("keeps identical names distinguishable beyond the palette size", () => {
  const sources = Array.from({ length: 15 }, (_, index) => ({
    id: String(index),
    name: "Example Tool",
  }));
  const tiles = productTiles(sources);
  expect(new Set(Array.from(tiles.values(), (tile) => tile.label)).size).toBe(
    sources.length,
  );
});
