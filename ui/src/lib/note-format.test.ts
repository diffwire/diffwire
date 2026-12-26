// @vitest-environment node
import { expect, it } from "vitest";
import { formatNote, LIMITS, type Piece, type Reply } from "./note-format";

async function format(pieces: Piece[], used = 0) {
  const replies: Reply[] = [];
  await formatNote({ pieces, used, colour: false }, (reply) => replies.push(reply));
  expect(replies.at(-1)).toEqual({ kind: "done" });
  return replies.find((reply) => reply.kind === "note")?.note;
}

const image = "![](https://a.example/b.png) ";

it.each([
  ["too many images", image.repeat(LIMITS.images + 1)],
  ["too much text", "x".repeat(LIMITS.source + 1)],
  ["too many elements", "a<br>".repeat(LIMITS.nodes / 2 + 1)],
  ["elements nested too deeply", "<blockquote>".repeat(LIMITS.depth + 1)],
  ["Markdown nested too deeply", "> ".repeat(20_000) + "x"],
  [
    "unclosed tags repeated in every later paragraph",
    Array.from({ length: 500 }, (_, i) => `<b title=${i}>`).join("") + "<p>x</p>".repeat(500),
  ],
  [
    "a table that is mostly empty cells",
    `${"|a".repeat(5000)}|\n${"|-".repeat(5000)}|\n${"|\n".repeat(5000)}`,
  ],
  [
    "a long address repeated by a short reference",
    `[a]: https://a.example/${"x".repeat(100_000)}\n\n${"[a] ".repeat(1000)}`,
  ],
])("refuses %s", async (_, markdown) => {
  expect(await format([{ markdown }])).toBeUndefined();
});

it("counts a note's parts together, with what is already shown", async () => {
  const half = { markdown: "a<br>".repeat(LIMITS.nodes / 4 - 100) };
  expect(await format([half])).toBeTruthy();
  expect(await format([half], LIMITS.nodes / 2 + 1000)).toBeUndefined();
  expect(await format([half, half, half])).toBeUndefined();
});

it("formats a dense note as large as the largest real ones", async () => {
  const line = "* fix(core): handle `case` when **input** is empty by @user in https://github.com/o/r/pull/1\n";
  const markdown = line.repeat(Math.ceil(125_000 / line.length));
  expect((await format([{ markdown }]))?.html[0]).toContain("<strong>input</strong>");
});
