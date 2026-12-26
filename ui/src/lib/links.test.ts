import { library } from "./state.svelte";
import { expect, it, vi } from "vitest";
import { checkNoteLink, extractTextDomain } from "./links";

it("holds custom release URLs for confirmation even without anchor text", () => {
  const open = vi.spyOn(library, "open").mockImplementation(() => {});
  try {
    const href = "https://example.org/release";
    library.openNoteLink(href, false);
    expect(open).not.toHaveBeenCalled();
    expect(library.pendingLink).toMatchObject({ href, reason: "custom" });
  } finally {
    library.pendingLink = null;
    open.mockRestore();
  }
});

it("extracts domains from URLs and bare hostnames while ignoring versions and filenames", () => {
  expect(extractTextDomain("https://docs.anthropic.com/en/api")).toBe(
    "docs.anthropic.com",
  );
  expect(extractTextDomain("http://www.github.com/org/repo")).toBe(
    "github.com",
  );
  expect(extractTextDomain("docs.openai.com/pricing")).toBe("docs.openai.com");
  expect(extractTextDomain("claude.ai")).toBe("claude.ai");

  expect(extractTextDomain("Release notes")).toBeNull();
  expect(extractTextDomain("v1.2.3")).toBeNull();
  expect(extractTextDomain("2026.12.15")).toBeNull();
  expect(extractTextDomain("CHANGELOG.md")).toBeNull();
  expect(extractTextDomain("package.json")).toBeNull();
  expect(extractTextDomain("demo.gif")).toBeNull();
  expect(extractTextDomain("src/main.ts")).toBeNull();
});

it("requires confirmation for Custom sources and mismatched URL/domain link text", () => {
  // Official source with descriptive text -> direct open
  expect(
    checkNoteLink("https://github.com/org/repo/pull/1", "#1", true),
  ).toEqual({ confirm: false, domain: "github.com" });

  // Official source with matching domain text -> direct open
  expect(
    checkNoteLink("https://www.github.com/org/repo", "github.com/org/repo", true),
  ).toEqual({ confirm: false, domain: "www.github.com" });

  // Official source with spoofed domain text -> confirm (mismatch)
  expect(
    checkNoteLink("https://evil.example/login", "https://claude.ai/login", true),
  ).toEqual({
    confirm: true,
    domain: "evil.example",
    reason: "mismatch",
    shownDomain: "claude.ai",
  });

  expect(
    checkNoteLink("https://evil.example", "clau\u200bde.ai", true).confirm,
  ).toBe(true);

  // Look-alike letters: Cyrillic "a" and "com", Greek "o".
  for (const shown of [
    "cl\u0430ude.ai",
    "cl\u0430ude.ai/login",
    "claude.\u0430i",
    "claude.\u0441\u043e\u043c",
    "g\u03bfogle.com",
  ]) {
    expect(checkNoteLink("https://evil.example/", shown, true)).toMatchObject({
      confirm: true,
      reason: "mismatch",
      shownDomain: expect.stringContaining("xn--"),
    });
  }
  // Variants of Latin letters and of the dot.
  for (const shown of [
    "claude.a\u2170",
    "claude\u2024ai",
    "claude\uff0eai",
    "\u{1d41c}laude.ai",
    "c\u2113aude.ai",
  ]) {
    expect(checkNoteLink("https://evil.example/", shown, true)).toMatchObject({
      confirm: true,
      shownDomain: "claude.ai",
    });
  }
  // Names and files next to words in other scripts are not addresses.
  for (const shown of [
    "Node.jsのリリース",
    "Next.js对比",
    "README.mdを参照",
    "CHANGELOG.中文.md",
    "修复.新增",
    "г.Москва",
    "docs.anthro…",
  ]) {
    expect(extractTextDomain(shown), shown).toBeNull();
  }
  // The same address in both places, also with the accent as a separate character.
  for (const shown of ["münchen.example", "www.mu\u0308nchen.example/de"]) {
    expect(checkNoteLink("https://münchen.example/", shown, true).confirm).toBe(false);
  }

  // Custom source always confirms, showing destination domain
  expect(
    checkNoteLink("https://example.org/release", "Read more", false),
  ).toEqual({
    confirm: true,
    domain: "example.org",
    reason: "custom",
    shownDomain: null,
  });
});
