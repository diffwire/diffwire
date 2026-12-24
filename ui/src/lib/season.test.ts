import { expect, it } from "vitest";
import { festive, snow } from "./season.svelte";

it("is festive from 1 December to 6 January only", () => {
  expect(festive(new Date(2026, 10, 30, 23, 59))).toBe(false);
  expect(festive(new Date(2026, 11, 1))).toBe(true);
  expect(festive(new Date(2027, 0, 6, 23, 59))).toBe(true);
  expect(festive(new Date(2027, 0, 7))).toBe(false);
  expect(festive(new Date(2027, 6, 1))).toBe(false);
});

it("follows the date while the app stays open and remembers the toggle", () => {
  snow.check(new Date(2027, 0, 7));
  expect(snow.season).toBe(false);
  snow.check(new Date(2027, 11, 24));
  expect(snow.season).toBe(true);
  const before = snow.on;
  snow.toggle();
  expect(snow.on).toBe(!before);
  expect(localStorage.getItem("diffwire.snow")).toBe(before ? "off" : "on");
  snow.toggle();
});
