import { expect, it } from "vitest";
import {
  blockText,
  highlightMatches,
  plainText,
  render,
  searchableText,
  textBlocks,
} from "./markdown";
it("keeps GFM and only safe HTTPS links", async () => {
  const fragment = await render(
    "|Flag|Use|\n|---|---|\n|a|b|\n\n[good](https://example.org) [bad](javascript:alert) [user](https://u:p@example.org) [local](file:///x)",
  );
  expect(fragment.querySelector("td")?.textContent).toBe("a");
  expect(fragment.querySelectorAll("a[href]")).toHaveLength(1);
  expect(fragment.querySelector("a[href]")?.textContent).toBe("good");
  expect(fragment.querySelector("a[href]")?.getAttribute("title")).toBe(
    "https://example.org",
  );
});

it("always sets title tooltip on note links to the real destination URL", async () => {
  const fragment = await render(
    '[claude.ai](https://evil.example/path "https://claude.ai")',
  );
  const anchor = fragment.querySelector("a[href]");
  expect(anchor?.getAttribute("href")).toBe("https://evil.example/path");
  expect(anchor?.getAttribute("title")).toBe("https://evil.example/path");
});
it("removes active content, styles, custom attributes and handlers", async () => {
  const fragment = await render(
    '<script>alert(1)</script><img src=x onerror=bad()><svg onload=bad()></svg><form><input></form><p onclick="bad()" style="position:fixed" data-tauri-drag-region>safe</p>',
  );
  expect(
    fragment.querySelector(
      "script,img,svg,form,input,[style],[onclick],[data-tauri-drag-region]",
    ),
  ).toBeNull();
});
it("never loads an image and links to it instead", async () => {
  const fragment = await render("![diagram](https://example.org/a.png) ![](https://example.org/b.png)");
  expect(fragment.querySelector("img, picture, [src], [style]")).toBeNull();
  const [described, plain] = fragment.querySelectorAll<HTMLAnchorElement>("a.media");
  expect(described.href).toBe("https://example.org/a.png");
  expect(described.textContent).toBe("diagram example.org");
  expect(described.title).toBe("https://example.org/a.png\ndiagram");
  expect(described.getAttribute("aria-label")).toBe("Open image: diagram example.org");
  expect(described.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(plain.textContent).toBe("Open image example.org");
  expect(plain.title).toBe("https://example.org/b.png");
  expect(plain.getAttribute("aria-label")).toBe("Open image: example.org");
});
it("describes an image it cannot open without linking to it", async () => {
  const fragment = await render(
    "![local](file:///bad) ![plain](http://example.org/a.png) ![user](https://u:p@example.org/a.png) ![]()",
  );
  expect(fragment.querySelector("a, img, button")).toBeNull();
  expect(Array.from(fragment.querySelectorAll(".media"), (el) => el.textContent)).toEqual([
    "local",
    "plain",
    "user",
    "Image unavailable",
  ]);
});
it("shows a description that was stored without an address, unescaped", async () => {
  const stored = String.raw`![Plain chart]() ![Inline \](https://evil.example/x) \<b>]() [![Linked]()](https://example.org/page)`;
  const fragment = await render(stored);
  expect(fragment.querySelector("img, [src]")).toBeNull();
  expect(Array.from(fragment.querySelectorAll("span.media"), (el) => el.textContent)).toEqual([
    "Plain chart",
    "Inline ](https://evil.example/x) <b>",
  ]);
  const link = fragment.querySelector("a")!;
  expect([link.textContent, link.href]).toEqual(["Linked", "https://example.org/page"]);
});
it("uses lazy dual-theme Shiki and keeps code inert", async () => {
  const fragment = await render('```js\nconst x = "<img src=x>"\n```');
  expect(fragment.querySelector(".shiki span[style]")).toBeTruthy();
  expect(fragment.querySelector("img")).toBeNull();
  expect(fragment.querySelector("pre")?.textContent).toContain("<img src=x>");
  expect(fragment.querySelector("button")?.textContent).toBe("Copy");
}, 20000);

it("highlights prefix matches case-insensitively without breaking links or attributes", async () => {
  const container = document.createElement("div");
  const fragment = await render(
    'Added [Agent Plugins](https://plugins.example.org/display) 1.1.0 and display tweaks.\n\nSee [docs](https://plugins.example.org/guide).',
  );
  container.replaceChildren(fragment);

  const hits = highlightMatches(container, "PL 1.1");
  expect(hits.map((node) => node.textContent)).toEqual(["Pl", "1.1"]);
  // Prefix semantics: "display" must not match "pl", and href attributes must not be touched.
  const links = container.querySelectorAll("a");
  expect(links).toHaveLength(2);
  expect(links[0].getAttribute("href")).toBe("https://plugins.example.org/display");
  expect(links[0].querySelector("mark.search-hit")?.textContent).toBe("Pl");
  expect(links[1].getAttribute("href")).toBe("https://plugins.example.org/guide");
  expect(links[1].querySelector("mark")).toBeNull();

  // Clearing search removes all highlights and restores clean text.
  expect(highlightMatches(container, null)).toEqual([]);
  expect(container.querySelectorAll("mark")).toHaveLength(0);
  expect(links[0].textContent).toBe("Agent Plugins");
});

it("handles hostile search queries and hostile markdown safely", async () => {
  const container = document.createElement("div");
  const fragment = await render(
    'Literal `<img src=x onerror=alert(1)>` and [a-z]+ text.\n\n<script>alert(1)</script>',
  );
  container.replaceChildren(fragment);

  const hits = highlightMatches(container, '<img [a-z]+ (.*)"');
  expect(hits.map((node) => node.textContent)).toEqual(["<img", "[a-z]+"]);
  expect(container.querySelector("script,img,[onerror]")).toBeNull();
  expect(container.querySelector("code")?.textContent).toBe(
    "<img src=x onerror=alert(1)>",
  );
});

it("highlights v-prefixed versions, apostrophe words, and C++/C# symbols in sync with FTS5", async () => {
  const container = document.createElement("div");
  const fragment = await render(
    "Release v0.1.17-nightly.20261217 and 1.13.1.\n\nIt's fast, it’s smooth, and its memory stays low; it shows no regressions.\n\nAdded C++20 and C# support for core code.",
  );
  container.replaceChildren(fragment);

  // (a) Digit-leading term highlights both bare and v-prefixed forms.
  expect(
    highlightMatches(container, "0.1.17").map((node) => node.textContent),
  ).toEqual(["v0.1.17"]);
  expect(
    highlightMatches(container, "v1.13.1").map((node) => node.textContent),
  ).toEqual(["1.13.1"]);

  // (b) Apostrophe words match as single words, never "it" + "s...".
  expect(
    highlightMatches(container, "it's").map((node) => node.textContent),
  ).toEqual(["It's", "it’s", "its"]);
  expect(
    highlightMatches(container, "its").map((node) => node.textContent),
  ).toEqual(["It's", "it’s", "its"]);
  // Searching "s" does not highlight the trailing "s" inside "It's".
  expect(
    highlightMatches(container, "s").map((node) => node.textContent),
  ).toEqual(["smooth", "stays", "shows", "support"].map((w) => w[0]));

  // (c) "+" and "#" stay part of words so "c++" / "c#" do not match "core" or "code".
  expect(
    highlightMatches(container, "c++").map((node) => node.textContent),
  ).toEqual(["C++"]);
  expect(
    highlightMatches(container, "c#").map((node) => node.textContent),
  ).toEqual(["C#"]);

  // (d) A lone symbol beside a word is not a term.
  expect(
    highlightMatches(container, "nightly -").map((node) => node.textContent),
  ).toEqual(["nightly"]);
});

it("reserves h1 for the reader and keeps publisher heading content", async () => {
  const fragment = await render("# **Publisher**\n\n<h1>HTML</h1>\n\n### Details");
  expect(fragment.querySelector("h1")).toBeNull();
  expect(fragment.querySelectorAll("h2")).toHaveLength(2);
  expect(fragment.querySelector("h2 strong")?.textContent).toBe("Publisher");
  expect(fragment.querySelector("h3")?.textContent).toBe("Details");
});

it("keeps an image a publisher wrapped in its own span", async () => {
  const fragment = await render("<span data-control>![Chart](https://example.org/a.png)</span>");
  expect(fragment.querySelector("a.media")?.textContent).toBe("Chart example.org");
});

it.each([
  ["a badge", "[![Build](https://img.example/b.svg)](https://ci.example/run)", "Build", ["img.example"]],
  ["no description", "[![](https://img.example/b.svg)](https://ci.example/run)", "ci.example", ["Open image img.example"]],
  ["two images", "[![A](https://img.example/a.svg) ![B](https://img.example/b.svg)](https://ci.example/run)", "A, B", ["img.example", "img.example"]],
  ["words too", "[See ![Chart](https://img.example/c.png)](https://ci.example/run)", "See ", ["Chart img.example"]],
  ["an image it cannot open", "[![Build](http://img.example/b.svg)](https://ci.example/run)", "Build", []],
])("keeps both the link and the image reachable: %s", async (_, markdown, text, images) => {
  const fragment = await render(markdown);
  expect(fragment.querySelector("a a, a button, img")).toBeNull();
  const link = fragment.querySelector<HTMLAnchorElement>("a:not(.media)")!;
  expect(link.href).toBe("https://ci.example/run");
  expect(link.title).toBe("https://ci.example/run");
  expect(link.textContent).toBe(text);
  const shown = Array.from(fragment.querySelectorAll<HTMLAnchorElement>("a.media"));
  expect(shown.map((image) => image.textContent?.trim())).toEqual(images);
  for (const image of shown) expect(image.hostname).toBe("img.example");
});

it("keeps an image whose surrounding link is unsafe", async () => {
  const fragment = await render("[![Build](https://img.example/b.svg)](http://ci.example)");
  expect(fragment.querySelectorAll("a")).toHaveLength(1);
  expect(fragment.querySelector("a.media")?.textContent).toBe("Build img.example");
});

it("always names an image's website, whatever its description says", async () => {
  const link = (await render("![github.com](https://evil.example/a.png)")).querySelector("a")!;
  expect(link.textContent).toBe("github.com evil.example");
  expect(link.querySelector("bdi")?.textContent).toBe("github.com");
  expect(link.title.split("\n")[0]).toBe("https://evil.example/a.png");
});

it("finds the same image text before and after an item is shown", async () => {
  const markdown =
    "See ![Chart](https://img.example/a.png) and [![Build](https://img.example/b.svg)](https://ci.example) [![](https://img.example/c.svg)](https://ci.example)";
  const shown = textBlocks(await render(markdown)).map(blockText);
  expect(await searchableText([markdown])).toEqual([shown]);
  expect(shown.join("")).toContain("Chart");
  expect(shown.join("")).toContain("Build");
  expect(shown.join("")).not.toMatch(/example|Open image/);
});

it("replaces a note with too many images by its text", async () => {
  const markdown = "![](https://a.example/b.png) ".repeat(80_000);
  const fragment = await render(markdown);
  expect(fragment.querySelector(".plain-notice")?.textContent).toContain("too large");
  expect(fragment.querySelectorAll("*").length).toBeLessThan(1000);
  expect(fragment.querySelector("a, svg")).toBeNull();
});

it("splits plain text into short blocks without losing any", () => {
  const lines = Array.from({ length: 2000 }, (_, i) => `line ${i} <img src=x>`);
  const blocks = Array.from(
    plainText(lines.join("\n")).querySelectorAll(".plain-text"),
    (block) => block.textContent!,
  );
  expect(blocks.join("\n")).toBe(lines.join("\n"));
  expect(Math.max(...blocks.map((block) => block.length))).toBeLessThanOrEqual(4000);
  const emoji = "x" + "😀".repeat(5000);
  const parts = Array.from(plainText(emoji).querySelectorAll(".plain-text"), (el) => el.textContent!);
  expect(parts.join("")).toBe(emoji);
  expect(parts.join("|")).not.toMatch(/\p{Surrogate}/u);
});

it("limits how many words it marks", () => {
  const container = document.createElement("div");
  container.append(...Array.from({ length: 30 }, () => {
    const block = document.createElement("div");
    block.textContent = "a ".repeat(1000);
    return block;
  }));
  expect(highlightMatches(container, "a")).toHaveLength(10_000);
  expect(highlightMatches(container, null)).toEqual([]);
  expect(container.firstElementChild?.childNodes).toHaveLength(1);
});
