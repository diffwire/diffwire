import { expect, it, vi } from "vitest";
import {
  keyAction,
  moveResult,
  matches,
  debounce,
  escapePattern,
  reloadKey,
} from "./actions";
it("maps scoped and global shortcuts independently of selection", () => {
  for (const [key, action] of Object.entries({
    j: "next",
    k: "previous",
    m: "toggle",
    o: "open",
    r: "refresh",
    "/": "search",
    ArrowDown: "next",
    ArrowUp: "previous",
  })) {
    expect(keyAction(new KeyboardEvent("keydown", { key }), true)).toBe(action);
  }
  // These activate the focused control.
  for (const key of ["Enter", " "]) {
    expect(
      keyAction(new KeyboardEvent("keydown", { key }), true),
    ).toBeUndefined();
  }
  for (const [key, action] of [
    ["M", "mark"],
    ["R", "refreshAll"],
    ["?", "shortcuts"],
  ]) {
    const event = new KeyboardEvent("keydown", { key, shiftKey: true });
    expect(keyAction(event, true)).toBe(action);
    expect(keyAction(event, false)).toBeUndefined();
  }
  expect(
    keyAction(new KeyboardEvent("keydown", { key: "?" }), true),
  ).toBe("shortcuts");
  expect(
    keyAction(new KeyboardEvent("keydown", { key: "r" }), false),
  ).toBeUndefined();
  expect(
    keyAction(new KeyboardEvent("keydown", { key: "k", ctrlKey: true }), false),
  ).toBe("palette");
});
it("suppresses letters in editors and during composition", () => {
  const input = document.createElement("input");
  input.onkeydown = (event) => {
    expect(keyAction(event, true)).toBeUndefined();
  };
  input.dispatchEvent(new KeyboardEvent("keydown", { key: "j" }));
  expect(
    keyAction(
      new KeyboardEvent("keydown", { key: "m", isComposing: true }),
      true,
    ),
  ).toBeUndefined();
});
it("filters command words literally and moves through visible results", () => {
  expect(matches("Refresh current view", "VIEW ref")).toBe(true);
  expect(matches("Refresh all", "[a-z]")).toBe(false);
  expect(new RegExp(escapePattern("[a-z]*")).test("value")).toBe(false);
  expect(moveResult("ArrowUp", 0, 3)).toBe(2);
  expect(moveResult("ArrowDown", 2, 3)).toBe(0);
  expect(moveResult("End", 0, 0)).toBe(0);
});
it("debounces searches, leaves FTS quoting to Rust and clears immediately", () => {
  vi.useFakeTimers();
  try {
    const send = vi.fn();
    const search = debounce(send);
    search("intermediate");
    search('a" OR *');
    vi.advanceTimersByTime(180);
    expect(send.mock.calls).toEqual([['a" OR *']]);
    search("stale");
    search("");
    vi.runAllTimers();
    expect(send.mock.calls.at(-1)).toEqual([""]);
  } finally {
    vi.useRealTimers();
  }
});

it("finds the next match from a text box and spots the reload keys", () => {
  const input = document.createElement("input");
  let action: string | undefined;
  input.onkeydown = (event) => (action = keyAction(event, true));
  input.dispatchEvent(new KeyboardEvent("keydown", { key: "F3" }));
  expect(action).toBe("findNext");
  const reload = (init: KeyboardEventInit) => reloadKey(new KeyboardEvent("keydown", init));
  expect(reload({ key: "F5", ctrlKey: true })).toBe(true);
  expect(reload({ key: "R", ctrlKey: true, shiftKey: true })).toBe(true);
  expect(reload({ key: "r" })).toBe(false);
});
