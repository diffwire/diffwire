/** Turns a note's Markdown into HTML and coloured code. Runs in `note.worker.ts`, without a DOM. */
import { Marked, type MarkedExtension } from "marked";
import markedShiki from "marked-shiki";
import { defaultTreeAdapter, parse, type DefaultTreeAdapterMap } from "parse5";

type ParentNode = DefaultTreeAdapterMap["parentNode"];

/** What one note may cost the window. The largest real notes stay far below these. */
export const LIMITS = {
  /** Characters of Markdown. */
  source: 512 * 1024,
  /** Characters of HTML, code and image details handed back. */
  output: 4 * 1024 * 1024,
  /** Elements, attributes and pieces of text on the page. */
  nodes: 60_000,
  images: 2_000,
  /** Nested elements. Layout and search visit every level. */
  depth: 100,
};
/** An image link holds an icon, a description and a website. */
const IMAGE_NODES = 12;
/** A code block's frame, language and copy button. */
const CODE_NODES = 6;

export type Piece = {
  markdown: string;
  /** Part of a list: code only gets a toolbar when fenced. */
  inline?: boolean;
};
export type Job = {
  pieces: Piece[];
  /** Nodes the rest of the note already uses. */
  used: number;
  colour: boolean;
};
/** An element the window builds itself, in place of a `<span>` holding `token` and its index. */
export type Block =
  | { kind: "image"; href: string; text: string }
  | { kind: "code"; code: string; language: string; coloured?: string };
export type Formatted = { html: string[]; token: string; blocks: Block[] };
export type Reply =
  /** The whole note. Its code is still plain. */
  | { kind: "note"; note: Formatted }
  | { kind: "coloured"; block: number; html: string }
  /** Nothing more will come. Without a note, it could not be formatted. */
  | { kind: "done" };

class TooLarge extends Error {}

class Budget {
  private output = 0;
  private images = 0;

  constructor(private nodes: number) {}

  add(cost: { nodes?: number; output?: number; images?: number }) {
    this.nodes += cost.nodes ?? 0;
    this.output += cost.output ?? 0;
    this.images += cost.images ?? 0;
    if (
      this.nodes > LIMITS.nodes ||
      this.output > LIMITS.output ||
      this.images > LIMITS.images
    )
      throw new TooLarge();
  }

  fits(nodes: number) {
    return this.nodes + nodes <= LIMITS.nodes;
  }
}

/**
 * Counts what the browser will build from this HTML, stopping at the limit. Unclosed tags are
 * repeated in every later block, so short HTML can become millions of elements.
 */
function measure(html: string, budget: Budget) {
  const count = (nodes = 1) => budget.add({ nodes });
  const document = parse(html, {
    treeAdapter: {
      ...defaultTreeAdapter,
      createElement(name, namespace, attributes) {
        count(1 + attributes.length);
        return defaultTreeAdapter.createElement(name, namespace, attributes);
      },
      createCommentNode(data) {
        count();
        return defaultTreeAdapter.createCommentNode(data);
      },
      // Text arrives word by word, and mostly joins the text before it.
      insertText(parent, text) {
        const before = parent.childNodes.length;
        defaultTreeAdapter.insertText(parent, text);
        count(parent.childNodes.length - before);
      },
      insertTextBefore(parent, text, reference) {
        const before = parent.childNodes.length;
        defaultTreeAdapter.insertTextBefore(parent, text, reference);
        count(parent.childNodes.length - before);
      },
    },
  });
  let level: ParentNode[] = [document];
  for (let depth = 0; level.length; depth++) {
    if (depth > LIMITS.depth) throw new TooLarge();
    level = level.flatMap((node) =>
      node.childNodes.filter((child): child is ParentNode & typeof child => "childNodes" in child),
    );
  }
}

/** Refuses a table before its empty cells are filled in, which can take gigabytes. */
function tableLimit(): MarkedExtension {
  let cells = 0;
  return {
    tokenizer: {
      table(source) {
        const head = source.indexOf("\n");
        const rule = source.indexOf("\n", head + 1);
        const end = rule < 0 ? source.length : rule;
        if (head < 0 || !/^[\s|:-]+$/.test(source.slice(head + 1, end))) return false;
        const columns = source.slice(0, head).split("|").length;
        for (let at = end; at >= 0 && at < source.length; at = source.indexOf("\n", at + 1)) {
          if (source[at + 1] === "\n") break;
          cells += columns;
          if (cells > LIMITS.nodes) throw new TooLarge();
        }
        return false;
      },
    },
  };
}

/** Markup and the blocks held back from it, or an error if the note is too large. */
async function convert({ pieces, used }: Job, budget = new Budget(used)): Promise<Formatted> {
  let source = 0;
  for (const { markdown } of pieces) source += markdown.length;
  if (source > LIMITS.source) throw new TooLarge();

  const token = `block-${crypto.randomUUID()}-`;
  const blocks: Block[] = [];
  const hold = (block: Block) => `<span>${token}${blocks.push(block) - 1}</span>`;
  const simple = new Marked({ gfm: true }, tableLimit());
  const rich = new Marked(
    { gfm: true },
    tableLimit(),
    {
      renderer: {
        image({ href, text }) {
          budget.add({ nodes: IMAGE_NODES, images: 1, output: href.length + text.length });
          // Marked leaves these escapes, which Rust adds to descriptions, in the text.
          const alt = text.replace(/\\([\\`<])/g, "$1").trim();
          return hold({ kind: "image", href, text: alt });
        },
      },
    },
    markedShiki({
      highlight(code, language) {
        budget.add({ nodes: CODE_NODES, output: code.length + language.length });
        return hold({ kind: "code", code, language });
      },
    }),
  );
  const html: string[] = [];
  for (const { markdown, inline } of pieces) {
    const plain = inline && !/```|~~~|!\[/.test(markdown);
    const markup = await (plain ? simple : rich).parse(markdown);
    budget.add({ output: markup.length });
    measure(markup, budget);
    html.push(markup);
  }
  return { html, token, blocks };
}

export async function formatNote(job: Job, reply: (message: Reply) => void) {
  const budget = new Budget(job.used);
  try {
    const note = await convert(job, budget);
    reply({ kind: "note", note });
    if (job.colour) await colour(note.blocks, budget, reply);
  } catch {
    /* Too large, or too deeply nested to parse. The window shows plain text instead. */
  }
  reply({ kind: "done" });
}

async function colour(blocks: Block[], budget: Budget, reply: (message: Reply) => void) {
  for (const [index, block] of blocks.entries()) {
    if (block.kind !== "code") continue;
    try {
      const { highlight } = await import("./highlight");
      const html = await highlight(block.code, block.language);
      const nodes = html.split("<span").length;
      // Code past the limit stays plain.
      if (!budget.fits(nodes)) continue;
      budget.add({ nodes });
      reply({ kind: "coloured", block: index, html });
    } catch {
      /* Plain text remains readable if a grammar fails. */
    }
  }
}
