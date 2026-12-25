// @vitest-environment node
import { expect, it } from "vitest";
import {
  FEED_WIDTH_KEY,
  MIN_FEED_WIDTH,
  MAX_FEED_WIDTH,
  clampFeedWidth,
  feedWidthBounds,
  loadFeedWidth,
  saveFeedWidth,
  stepFeedWidth,
} from "./splitter";

it("computes sensible min/max bounds within the 960px minimum window", () => {
  expect(feedWidthBounds(960, 208)).toEqual({ min: MIN_FEED_WIDTH, max: 391 });
  expect(feedWidthBounds(1280, 230)).toEqual({
    min: MIN_FEED_WIDTH,
    max: MAX_FEED_WIDTH,
  });
  expect(clampFeedWidth(500, 960, 208)).toBe(391);
  expect(clampFeedWidth(100, 960, 208)).toBe(MIN_FEED_WIDTH);
});

it("supports ArrowLeft, ArrowRight, Shift steps, Home and End", () => {
  expect(stepFeedWidth("ArrowRight", 300, 1280, 230, false)).toBe(316);
  expect(stepFeedWidth("ArrowLeft", 300, 1280, 230, true)).toBe(252);
  expect(stepFeedWidth("Home", 300, 960, 208)).toBe(MIN_FEED_WIDTH);
  expect(stepFeedWidth("End", 300, 960, 208)).toBe(391);
  expect(stepFeedWidth("Enter", 300, 960, 208)).toBeNull();
});

it("persists and resets width in storage safely", () => {
  const map = new Map<string, string>();
  const storage = {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => {
      map.set(key, value);
    },
    removeItem: (key: string) => {
      map.delete(key);
    },
  };
  expect(loadFeedWidth(storage)).toBeNull();
  saveFeedWidth(342.4, storage);
  expect(map.get(FEED_WIDTH_KEY)).toBe("342");
  expect(loadFeedWidth(storage)).toBe(342);
  saveFeedWidth(null, storage);
  expect(loadFeedWidth(storage)).toBeNull();
});
