// @vitest-environment node
import { expect, it } from "vitest";
import {
  channelLabel,
  checkStatus,
  exact,
  feedCount,
  navigation,
  publication,
  relative,
  shortcut,
  statusLabel,
  trustLabel,
  versionLabel,
} from "./format";
const date = "2026-12-10T12:00:00Z";
const now = Date.parse(date);
it("formats elapsed time and tolerates future clocks", () => {
  expect(relative(date, now - 1000)).toBe("just now");
  expect(relative(date, now + 120000)).toBe("2 min");
  expect(relative(date, now + 3600000)).toBe("1 hr");
  expect(relative(date, now + 86400000)).toBe("1 d");
});
it("never presents a local estimate as the publication date", () => {
  const row = {
    published_at: date,
    first_seen_at: "2026-12-10T12:05:00Z",
    published_at_estimated: true,
    published_time_known: true,
    official: true,
  };
  expect(publication(row, now + 600000)).toBe("First seen 5 min");
  expect(publication(row)).toMatch(/^Date unknown/);
  expect(
    publication({ ...row, published_at_estimated: false }, now + 600000),
  ).toBe("10 min");
});
it("leaves Enter and Space to focused controls and reserves O for the browser", () => {
  expect(shortcut("Enter")).toBeUndefined();
  expect(shortcut(" ")).toBeUndefined();
  expect(shortcut("o")).toBe("open");
  expect(shortcut("m")).toBe("toggle");
});

it("moves with j/k and arrows without wrapping", () => {
  expect(navigation("j", -1, 0)).toBe(-1);
  expect(navigation("j", 0, 2)).toBe(1);
  expect(navigation("ArrowDown", 1, 2)).toBe(1);
  expect(navigation("k", 1, 2)).toBe(0);
  expect(navigation("ArrowUp", 0, 2)).toBe(0);
  expect(navigation("m", 1, 2)).toBe(1);
});

it("shows version when present, else short UTC publication date or Date unknown", () => {
  expect(
    versionLabel({
      version: "2.1.352",
      published_at: "2026-12-18T00:00:00Z",
      published_at_estimated: false,
    }),
  ).toBe("2.1.352");
  expect(
    versionLabel({
      version: null,
      published_at: "2026-12-18T00:00:00Z",
      published_at_estimated: false,
    }),
  ).toBe("18 Dec 2026");
  expect(
    versionLabel({
      version: "   ",
      published_at: "2026-12-18T00:00:00Z",
      published_at_estimated: false,
    }),
  ).toBe("18 Dec 2026");
  expect(
    versionLabel({
      version: null,
      published_at: "2026-12-18T00:00:00Z",
      published_at_estimated: true,
    }),
  ).toBe("Date unknown");
});

it("labels source health and trust for display", () => {
  expect(statusLabel("blocked_by_host")).toBe("blocked by host");
  expect(statusLabel("ok")).toBe("ok");
  expect(trustLabel({ official: true })).toBe("Official");
  expect(trustLabel({ official: false })).toBe("Custom");
});

it("omits time-zone labels from exact local dates", () => {
  const formatted = exact("2026-12-19T12:30:00Z");
  expect(formatted).not.toMatch(/\b(GMT|UTC)\b/i);
  expect(exact(null)).toBe("Never");
});

it("labels release channels, sync progress, and view counts", () => {
  expect(channelLabel("stable")).toBeNull();
  expect(channelLabel("nightly")).toBe("Nightly");
  expect(channelLabel("beta")).toBe("Beta");
  expect(channelLabel("rc")).toBe("RC");
  expect(channelLabel("prerelease")).toBe("Pre-release");
  expect(checkStatus(7, 9, date, now)).toBe("Checking 3 of 9…");
  expect(checkStatus(0, 9, date, now + 120000)).toBe("Checked 2 min ago");
  expect(checkStatus(0, 0, date, now)).toBe("Checked just now");
  expect(checkStatus(0, 0, null, now)).toBe("Never checked");
  expect(feedCount(312, 48)).toBe("312 releases · 48 unread");
  expect(feedCount(1, 0)).toBe("1 release · 0 unread");
});

it("keeps calendar dates in UTC in feed and detail while retaining real midnight", () => {
  const row = {
    published_at: "2026-12-18T00:00:00Z",
    first_seen_at: date,
    published_at_estimated: false,
    published_time_known: false,
    official: true,
  };
  expect(publication(row)).toBe("18 Dec 2026");
  expect(publication(row, now)).toBe("18 Dec 2026");
  expect(publication({ ...row, published_time_known: true })).toBe(
    exact(row.published_at),
  );
});
