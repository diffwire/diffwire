import { mount, type Component } from "svelte";
import ImageIcon from "@lucide/svelte/icons/image";
import ImageOff from "@lucide/svelte/icons/image-off";
import DOMPurify from "dompurify";
import { escapePattern } from "./actions";
import type { Block, Formatted, Piece } from "./note-format";
import { formatInWorker } from "./note-worker";

export type SearchTerm = {
  /** Term with straight/curly apostrophes removed, matching the FTS5 index. */
  normalized: string;
  /** True when the term starts with a digit or `v` + digit and matches both forms. */
  versionVariant: boolean;
};

/**
 * Parse a search query using the same term rules as Rust's FTS5 query builder
 * (documented in docs/search.md): whitespace split, apostrophe stripping, and
 * optional `v`-prefix pairing for digit-leading / `v`+digit tokens. Lone symbols
 * are left out unless there is nothing else.
 */
export function parseSearchTerms(query: string | null | undefined): SearchTerm[] {
  const seen = new Map<string, SearchTerm>();
  for (const raw of (query ?? "").trim().split(/\s+/)) {
    if (!raw) continue;
    const stripped = raw.replace(/['’]/g, "");
    const normalized = stripped || raw;
    const key = normalized.toLowerCase();
    if (seen.has(key)) continue;
    const versionVariant = /^[vV]?\d/.test(normalized);
    seen.set(key, { normalized, versionVariant });
  }
  const terms = Array.from(seen.values());
  const words = terms.filter((term) => /[\p{L}\p{N}+#]/u.test(term.normalized));
  return (words.length ? words : terms).sort(
    (a, b) => b.normalized.length - a.normalized.length,
  );
}

/** Allow optional straight/curly apostrophes inside word-letter runs so "its" matches "it's". */
function apostropheFlexPattern(term: string): string {
  const chars = Array.from(term);
  let out = "";
  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i];
    if (
      i > 0 &&
      /[\p{L}\p{N}]/u.test(chars[i - 1]) &&
      /\p{L}/u.test(ch)
    ) {
      out += "['’]?";
    }
    out += escapePattern(ch);
  }
  return out;
}

export function searchPrefixPattern(query: string | null | undefined) {
  const terms = parseSearchTerms(query);
  if (!terms.length) return null;
  const parts = terms.map(({ normalized, versionVariant }) => {
    const body = versionVariant
      ? `v?${apostropheFlexPattern(normalized.replace(/^[vV](?=\d)/, ""))}`
      : apostropheFlexPattern(normalized);
    // Match the FTS5 word-character set (Unicode letters/digits plus '+' and '#')
    // and never start mid-word after an internal apostrophe (e.g. "s" inside "it's").
    return /^[\p{L}\p{N}+#]/u.test(normalized)
      ? `(?<![\\p{L}\\p{N}+#]|[\\p{L}\\p{N}]['’])${body}`
      : body;
  });
  return new RegExp(parts.join("|"), "giu");
}

export type HighlightSegment = { text: string; hit: boolean };

export function highlightSegments(
  text: string,
  queryOrPattern: string | RegExp | null | undefined,
): HighlightSegment[] {
  if (!text) return [];
  const pattern =
    typeof queryOrPattern === "string" || queryOrPattern == null
      ? searchPrefixPattern(queryOrPattern)
      : queryOrPattern;
  if (!pattern) return [{ text, hit: false }];
  pattern.lastIndex = 0;
  const segments: HighlightSegment[] = [];
  let cursor = 0;
  for (const match of text.matchAll(pattern)) {
    const start = match.index ?? 0;
    const value = match[0];
    if (!value) continue;
    if (start > cursor) {
      segments.push({ text: text.slice(cursor, start), hit: false });
    }
    segments.push({ text: value, hit: true });
    cursor = start + value.length;
  }
  if (cursor === 0) return [{ text, hit: false }];
  if (cursor < text.length) {
    segments.push({ text: text.slice(cursor), hit: false });
  }
  return segments;
}

/** Text under these is never searchable: code toolbars, controls and the app's own words. */
export const UNSEARCHABLE = "button, script, style, .fence > div, .media-note, .plain-notice";

/** Marks past this many are left out. A search still finds the words. */
const MAX_MARKS = 10_000;

export function highlightMatches(
  root: ParentNode,
  query: string | null | undefined,
): HTMLElement[] {
  const existing = Array.from(root.querySelectorAll("mark.search-hit"));
  const parents = new Set<Node>();
  for (const mark of existing) {
    if (!mark.parentNode) continue;
    parents.add(mark.parentNode);
    mark.replaceWith(document.createTextNode(mark.textContent ?? ""));
  }
  for (const parent of parents) parent.normalize();
  const pattern = searchPrefixPattern(query);
  if (!pattern) return [];
  const owner = root.ownerDocument ?? document;
  const walker = owner.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const parent = node.parentElement;
    if (!node.data || parent?.closest(`${UNSEARCHABLE}, mark`))
      continue;
    nodes.push(node);
  }
  const hits: HTMLElement[] = [];
  for (const node of nodes) {
    if (hits.length >= MAX_MARKS) break;
    const text = node.data;
    pattern.lastIndex = 0;
    let cursor = 0;
    let fragment: DocumentFragment | null = null;
    for (const match of text.matchAll(pattern)) {
      const start = match.index ?? 0;
      const value = match[0];
      if (!value) continue;
      fragment ??= owner.createDocumentFragment();
      if (start > cursor) {
        fragment.append(owner.createTextNode(text.slice(cursor, start)));
      }
      const mark = owner.createElement("mark");
      mark.className = "search-hit";
      mark.textContent = value;
      fragment.append(mark);
      hits.push(mark);
      cursor = start + value.length;
    }
    if (fragment) {
      if (cursor < text.length) {
        fragment.append(owner.createTextNode(text.slice(cursor)));
      }
      node.replaceWith(fragment);
    }
  }
  return hits;
}

function safeLink(value: string) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" && !url.username && !url.password;
  } catch {
    return false;
  }
}

const ALLOWED_TAGS = [
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "p",
  "blockquote",
  "ul",
  "ol",
  "li",
  "strong",
  "em",
  "del",
  "s",
  "b",
  "i",
  "table",
  "thead",
  "tbody",
  "th",
  "tr",
  "td",
  "br",
  "hr",
  "pre",
  "code",
  "a",
  "details",
  "summary",
  "kbd",
  "span",
];

const icons = new Map<Component, Node>();

function icon(component: Component) {
  let drawn = icons.get(component);
  if (!drawn) {
    const holder = document.createElement("span");
    mount(component, { target: holder });
    drawn = holder.querySelector("svg")!;
    icons.set(component, drawn);
  }
  return drawn.cloneNode(true);
}

function mediaNote(text: string) {
  const note = document.createElement("span");
  note.className = "media-note";
  note.textContent = text;
  return note;
}

/**
 * Stands in for an image, which the app never loads: a link that opens it in the browser, or
 * plain text when its address isn't one the app may open. App.svelte handles the click.
 */
function imageControl(href: string, alt: string): HTMLElement {
  const label = document.createElement("bdi");
  label.textContent = alt;
  if (!safeLink(href)) {
    const missing = document.createElement("span");
    missing.className = "media";
    missing.title = "This image has no HTTPS address to open";
    missing.append(icon(ImageOff), alt ? label : mediaNote("Image unavailable"));
    return missing;
  }
  const { href: address, hostname } = new URL(href);
  const link = document.createElement("a");
  link.className = "media";
  link.href = address;
  // The address comes first, so a description cannot pass for it.
  link.title = alt ? `${address}\n${alt}` : address;
  link.setAttribute("aria-label", `Open image: ${alt ? `${alt} ` : ""}${hostname}`);
  // The space keeps the description and the website apart when copied.
  link.append(icon(ImageIcon), alt ? label : mediaNote("Open image"), " ", mediaNote(hostname));
  return link;
}

/** Moves images out of the links around them, because a link cannot hold another one. */
function separateLinkedImages(fragment: DocumentFragment) {
  for (const anchor of fragment.querySelectorAll<HTMLAnchorElement>("a:not(.media)")) {
    const images = Array.from(anchor.querySelectorAll<HTMLElement>(".media"));
    if (!images.length) continue;
    for (const image of images) image.remove();
    if (anchor.textContent?.trim()) {
      anchor.after(...images.flatMap((image) => [" ", image]));
      continue;
    }
    if (!anchor.hasAttribute("href")) {
      anchor.replaceWith(...images);
      continue;
    }
    // Only images, such as a badge: their descriptions become the link's text.
    const labels = images.flatMap((image) => image.querySelector("bdi") ?? []);
    const names = labels.map((label) => label.textContent).join(", ");
    anchor.replaceChildren(names || mediaNote(new URL(anchor.href).hostname));
    for (const label of labels) label.remove();
    const group = document.createElement("span");
    group.className = "media-group";
    anchor.replaceWith(group);
    group.append(anchor, ...images.filter((image) => image.matches("a")));
  }
}

function codeBlock(code: string, language: string, coloured?: string) {
  const plain = document.createElement("pre");
  plain.textContent = code;
  // Sanitised apart from publisher markup, because only the colours may use styles.
  const block =
    coloured &&
    DOMPurify.sanitize(coloured, {
      RETURN_DOM_FRAGMENT: true,
      ALLOWED_TAGS: ["pre", "code", "span"],
      ALLOWED_ATTR: ["style", "class"],
    })?.querySelector("pre");
  const container = document.createElement("div");
  container.className = "fence";
  const bar = document.createElement("div");
  const copy = document.createElement("button");
  copy.textContent = "Copy";
  bar.append(language || "Text", copy);
  container.append(bar, block || plain);
  return container;
}

function buildBlock(block: Block) {
  return block.kind === "image"
    ? imageControl(block.href, block.text)
    : codeBlock(block.code, block.language, block.coloured);
}

/** Puts in the elements the app builds itself, held back while the publisher's markup is sanitised. */
function restoreBlocks(fragment: DocumentFragment, { token, blocks }: Formatted) {
  for (const span of fragment.querySelectorAll("span")) {
    // A publisher's own span around an image is not the placeholder.
    if (span.childElementCount || !span.textContent?.startsWith(token)) continue;
    const block = blocks[Number(span.textContent.slice(token.length))];
    if (block) span.replaceWith(buildBlock(block));
  }
}

function sanitizeHtml(html: string, note: Formatted): DocumentFragment {
  const fragment = DOMPurify.sanitize(html, {
    RETURN_DOM_FRAGMENT: true,
    ALLOWED_TAGS,
    ALLOWED_ATTR: ["href", "title", "start"],
    ALLOW_DATA_ATTR: false,
    ALLOW_ARIA_ATTR: false,
  });
  if (!fragment) throw new Error("Could not safely display this release.");
  // The reader owns the single page title, including in original view.
  for (const title of fragment.querySelectorAll("h1")) {
    const heading = document.createElement("h2");
    heading.append(...title.childNodes);
    title.replaceWith(heading);
  }
  for (const anchor of fragment.querySelectorAll("a")) {
    const href = anchor.getAttribute("href") ?? "";
    if (!safeLink(href)) {
      anchor.removeAttribute("href");
      anchor.removeAttribute("title");
    } else {
      anchor.setAttribute("title", href);
    }
  }
  if (note.blocks.length) {
    restoreBlocks(fragment, note);
    separateLinkedImages(fragment);
  }
  return fragment;
}

function unwrapSingleParagraph(fragment: DocumentFragment): DocumentFragment {
  if (
    fragment.childElementCount === 1 &&
    fragment.firstElementChild?.tagName === "P" &&
    Array.from(fragment.childNodes).every(
      (node) =>
        node === fragment.firstElementChild ||
        (node.nodeType === Node.TEXT_NODE && !node.textContent?.trim()),
    )
  ) {
    const p = fragment.firstElementChild;
    const inline = document.createDocumentFragment();
    inline.append(...Array.from(p.childNodes));
    return inline;
  }
  return fragment;
}

const TEXT_BLOCKS =
  "p, li, h1, h2, h3, h4, h5, h6, th, td, pre, blockquote, summary, div, small, button, .area-tag";

/**
 * Searchable text nodes, grouped so a phrase can cross inline formatting but not blocks.
 * Text under `also` is included although it is normally unsearchable.
 */
export function textBlocks(root: Node, also?: string): Text[][] {
  const blocks: Text[][] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let current: Element | null | undefined;
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const parent = node.parentElement;
    if (
      parent?.closest(UNSEARCHABLE) &&
      !(also && parent.closest(also))
    )
      continue;
    const block = parent?.closest(TEXT_BLOCKS) ?? null;
    if (block === current) blocks.at(-1)!.push(node);
    else blocks.push([node]);
    current = block;
  }
  return blocks;
}

export function blockText(nodes: Text[]) {
  return nodes.map((node) => node.data).join("");
}

/** The text rendered items expose to find-in-reader, by the same rules as the DOM walkers. */
export async function searchableText(items: string[]): Promise<string[][]> {
  const note = await formatInWorker({
    pieces: items.map((markdown) => ({ markdown, inline: true })),
    used: 0,
    colour: false,
  });
  if (!note) return items.map((markdown) => [markdown]);
  return note.html.map((html) => textBlocks(sanitizeHtml(html, note)).map(blockText));
}

/**
 * The parts of one note, or null if it is too large or complex to format. `used` counts the
 * elements the rest of the note takes.
 */
export async function renderAll(
  pieces: Piece[],
  used = 0,
  signal?: AbortSignal,
): Promise<DocumentFragment[] | null> {
  const note = await formatInWorker({ pieces, used, colour: true }, signal);
  if (!note || signal?.aborted) return null;
  return note.html.map((html, index) => {
    const fragment = sanitizeHtml(html, note);
    return pieces[index].inline ? unwrapSingleParagraph(fragment) : fragment;
  });
}

/** One piece of Markdown, as plain text if it is too large or complex to format. */
export async function render(markdown: string, signal?: AbortSignal) {
  const fragments = await renderAll([{ markdown }], 0, signal);
  return fragments?.[0] ?? plainText(signal?.aborted ? "" : markdown);
}

/** Short enough that the browser can lay out only the blocks near the screen. */
const PLAIN_BLOCK = 4000;

/** The published text without formatting, cheap to show at any size. */
export function plainText(text: string) {
  const fragment = document.createDocumentFragment();
  const notice = document.createElement("p");
  notice.className = "plain-notice";
  notice.textContent = "This note is too large or complex to format, so it is shown as plain text.";
  fragment.append(notice);
  for (let start = 0; start < text.length; ) {
    let end = start + PLAIN_BLOCK;
    if (end < text.length) {
      const block = text.slice(start, end);
      const cut = block.lastIndexOf("\n") + 1 || block.lastIndexOf(" ") + 1;
      if (cut) end = start + cut;
      // Keep both halves of a character such as an emoji together.
      else if (/[\uD800-\uDBFF]$/.test(block)) end--;
    }
    const block = document.createElement("div");
    block.className = "plain-text";
    // Each block starts its own line, so the break before it is not needed.
    block.textContent = text.slice(start, end).replace(/\n$/, "");
    fragment.append(block);
    start = end;
  }
  return fragment;
}

export function article(node: HTMLElement, content: DocumentFragment) {
  node.replaceChildren(content);
  async function copy(event: MouseEvent) {
    const button = event.target;
    if (!(button instanceof HTMLButtonElement)) return;
    const code = button.closest(".fence")?.querySelector("pre")?.textContent;
    if (code === undefined || code === null) return;
    try {
      await navigator.clipboard.writeText(code);
      button.textContent = "Copied";
    } catch {
      button.textContent = "Copy failed";
    }
    setTimeout(() => (button.textContent = "Copy"), 2000);
  }
  node.addEventListener("click", copy);
  return {
    update(next: DocumentFragment) {
      if (next === content) return;
      content = next;
      node.replaceChildren(next);
    },
    destroy() {
      node.removeEventListener("click", copy);
    },
  };
}
