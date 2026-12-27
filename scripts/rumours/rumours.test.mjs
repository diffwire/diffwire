import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { families, namesIn, sameModel, styled } from "./names.mjs";
import { embeddedPosts, feedItems, isComment, isInvented, releasedModels } from "./sources.mjs";
import { findRumours, problems, update } from "./update.mjs";

const now = Date.parse("2026-12-27T12:00:00Z");
const labs = [
  { id: "openai", name: "OpenAI" },
  { id: "anthropic", name: "Anthropic" },
  { id: "google", name: "Google" },
  { id: "xai", name: "xAI" },
  { id: "alibaba", name: "Alibaba" },
  { id: "mistral", name: "Mistral" },
  { id: "moonshotai", name: "Moonshot AI" },
  { id: "zai", name: "Z.ai", owner: "zhipuai" },
];
const model = (lab, name, released) => ({ lab, name, released });
const released = [
  model("openai", "GPT-6.3 Astra", "2026-12-11"),
  model("openai", "GPT-6.2 Sol", "2026-11-17"),
  model("openai", "GPT-6 Luna", "2026-09-22"),
  model("openai", "GPT-5 Nano", "2025-08-07"),
  model("anthropic", "Claude Sonnet 5.6", "2026-12-21"),
  model("google", "Gemini 4 Neon", "2026-11-18"),
  model("google", "Gemini 4 Hydrogen", "2026-11-12"),
  model("google", "Gemini 3.8 Flash Fast", "2026-09-02"),
  model("xai", "Grok Build 4.7", "2026-12-01"),
  model("xai", "Grok 4 Non-Reasoning", "2026-01-01"),
  model("alibaba", "Qwen4 Max", "2026-11-20"),
  model("mistral", "Mistral 5 Flash", "2026-12-17"),
  model("moonshotai", "Kimi K3.1 Pro", "2026-10-23"),
];
const claim = { kind: "claim", who: "TestingCatalog", text: "Named it.", date: "2026-12-26", url: "https://example.org/old" };
const rumour = (lab, name, extra = {}) => ({
  id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"),
  lab,
  name,
  summary: "By hand.",
  expected: null,
  checked: "2026-12-27",
  evidence: [claim],
  ...extra,
});
const rumours = [rumour("google", "Gemini 4 Neon 2")];
const page = (text, extra = {}) => ({ kind: "claim", who: "Page", title: "", text, date: "2026-12-27", url: "https://example.org/a", ...extra });
const find = (pages, extra = {}) => findRumours({ pages, rumours, released, out: [], labs, ...extra });
const names = (text, extra) => find([page(text, extra)]).map((item) => item.name);
const run = (list, found, extra = {}) =>
  update({ rumours: list, state: { added: [], mentioned: {} }, found, released, labs, now, ...extra });

test("new names are found and written as the lab writes them", () => {
  assert.deepEqual(names("AiBattle estimates that GPT-6.3 Sol should score around 170."), ["GPT-6.3 Sol"]);
  assert.deepEqual(names("gpt-6.3-sol"), ["GPT-6.3 Sol"]);
  assert.deepEqual(names("claude-5-7-sonnet"), ["Claude Sonnet 5.7"]);
  assert.deepEqual(names("Grok 5 and GPT-7 are in training."), ["Grok 5", "GPT-7"]);
  assert.deepEqual(names("The name Gemini 4 Krypton is in the app."), ["Gemini 4 Krypton"]);
  assert.deepEqual(names("Gemini 4 Hydrogen Fast and gemini-4-neon-3 were seen."), ["Gemini 4 Hydrogen Fast", "Gemini 4 Neon 3"]);
  assert.equal(styled(namesIn("qwen-5")[0], released), "Qwen5");
});

test("listed models are left out however they are written", () => {
  for (const text of ["GPT 6.3 Astra", "Gemini 4", "Neon Gemini 4 Neon", "Kimi 3.1 Pro", "Gemini 4 Neon Leaks early", "mistral-5-0-flash"])
    assert.deepEqual(names(text), [], text);
  assert.deepEqual(find([page("Kimi K3.2 Flash")], { out: ["MoonshotAI: Kimi K3.2 Flash"] }), []);
});

test("old versions, sizes, apps and stray words are not new models", () => {
  for (const text of ["GPT-4.1 is retired", "Kimi 15 times faster", "GPT-6.30.1", "Gemini Notebook 5", "MyGPT-7", "qwen4-max non-thinking"])
    assert.deepEqual(names(text), [], text);
  assert.deepEqual(names("", { title: "Gemini 4 Disables Safeguards" }), []);
  assert.deepEqual(names("Grok 4.8 is close. Grok 4.8 Artificial Analysis scores leaked."), ["Grok 4.8"]);
});

test("a launch article is not a rumour", () => {
  assert.deepEqual(names("Kimi K3.2 Flash is here.", { title: "Moonshot launches Kimi K3.2 Flash" }), []);
  assert.deepEqual(names("", { title: "Moonshot prepares to launch Kimi K3.2 Flash" }), ["Kimi K3.2 Flash"]);
});

test("a lab's own post counts only when it says that a model is coming", () => {
  const official = { kind: "official", lab: "xai", who: "Elon Musk" };
  const [found] = find([page("Grok 1.7T releases next week as Grok 4.8. Better than Grok 4.7.", official)]);
  assert.deepEqual([found.name, found.evidence.who, found.evidence.text], ["Grok 4.8", "Elon Musk", "“Grok 1.7T releases next week as Grok 4.8.”"]);
  assert.deepEqual(names("Grok 4.8 is bearing Neon on several benchmarks.", official), []);
  assert.deepEqual(names("GPT-7 is coming soon.", official), []);
});

test("posts from X are read from the pages that embed them", () => {
  const post = (handle, text) =>
    `<blockquote class="twitter-tweet"><p lang="en">${text}</p>— A Name (@${handle}) <a href="https://twitter.com/${handle}/status/12?ref=x">December 18, 2026</a></blockquote>`;
  const [musk, other] = embeddedPosts(post("elonmusk", "Soon — really (@you)<br>Grok 5 https://t.co/abc") + post("someone", "Hi"));
  assert.deepEqual(musk, { lab: "xai", who: "A Name", text: "Soon — really (@you)\nGrok 5", date: "2026-12-18", url: "https://x.com/elonmusk/status/12" });
  assert.equal(other.lab, undefined);
});

test("only recent feed items are read", () => {
  const item = (date) => `<item><title><![CDATA[A &amp; B]]></title><link>https://example.org/${date}</link><pubDate>${date}</pubDate></item>`;
  const items = feedItems(item("2026-12-26") + item("2026-12-01") + item("2027-01-05"), now);
  assert.deepEqual(items.map((found) => [found.title, found.url]), [["A & B", "https://example.org/2026-12-26"]]);
});

test("made-up names in tests and comments are not sightings", () => {
  for (const path of ["codex-rs/tui/src/model_welcome_tests.rs", "tests/a.py", "src/app.test.ts", "docs/examples/a.md"]) assert.ok(isInvented(path), path);
  for (const path of ["src/latest.ts", "docs/models.md"]) assert.ok(!isInvented(path), path);
  assert.ok(isComment("a.ts", " * while `@qwen-5.1` stays whole"));
  assert.ok(!isComment("a.md", "# Qwen5.1"));
  assert.ok(!isComment("a.py", '    "qwen5.1",'));
});

test("a new rumour gets plain wording, a link and a rating from its evidence", () => {
  const { rumours: list, state } = run(rumours, find([page("GPT-6.3 Sol")]));
  assert.deepEqual(problems(list, labs), []);
  assert.equal(list[1].id, "gpt-6-3-sol");
  assert.equal(list[1].summary, "Named by Page. No announcement from OpenAI has been found.");
  assert.equal(list[1].evidence[0].kind, "claim");
  assert.deepEqual(state, { added: ["GPT-6.3 Sol", "Gemini 4 Neon 2"], mentioned: { "gpt-6-3-sol": "2026-12-27" } });
});

test("an entry that somebody deleted stays deleted", () => {
  const added = ["Kimi K3.2 Flash"];
  assert.deepEqual(run([], find([page("kimi-3.2-flash")]), { state: { added, mentioned: {} } }).rumours, []);
});

test("nothing is added when the lists of released models could not be read", () => {
  assert.equal(run(rumours, find([page("GPT-6.3 Sol")]), { canAdd: false }).rumours.length, 1);
});

test("better evidence replaces the summary and more claims change nothing", () => {
  const same = run(rumours, find([page("Gemini 4 Neon 2")]));
  assert.deepEqual([same.rumours, same.log], [rumours, []]);
  const { rumours: list } = run(rumours, find([page("Gemini 4 Neon 2 is coming soon.", { kind: "official", lab: "google", who: undefined })]));
  assert.equal(list[0].summary, "Google has said that it is coming.");
  assert.deepEqual(list[0].evidence.map((item) => [item.kind, item.who]), [["official", "Google"], ["claim", "TestingCatalog"]]);
});

test("a rumour that nobody mentions is dropped and can return", () => {
  const aged = (kind, date) => rumour("xai", "Grok 5", { evidence: [{ ...claim, kind, date }] });
  const left = (item, extra) => run([item], [], extra);
  assert.equal(left(aged("claim", "2026-10-28")).rumours.length, 1);
  const { rumours: list, state } = left(aged("claim", "2026-10-27"));
  assert.deepEqual([list, state], [[], { added: [], mentioned: {} }]);
  assert.equal(left(aged("claim", "2026-10-27"), { state: { added: [], mentioned: { "grok-5": "2026-12-20" } } }).rumours.length, 1);
  assert.equal(left(aged("official", "2026-10-27")).rumours.length, 1);
  assert.equal(left(aged("official", "2026-06-01")).rumours.length, 0);
  const promised = { ...aged("claim", "2026-06-01"), expected: { text: "January", who: "xAI", by: "2027-01-31" } };
  assert.equal(left(promised).rumours.length, 1);
});

test("a rumour that shipped is kept as it was", () => {
  const shipped = rumour("openai", "GPT-6.3 Pro", { released_as: "GPT-6.3 Astra", checked: "2026-01-01", evidence: [{ ...claim, date: "2026-01-01" }] });
  assert.deepEqual(run([shipped], []).rumours, [shipped]);
});

test("a page that is misread does not fill the list", () => {
  const text = Array.from({ length: 11 }, (_, i) => `gpt-7.${i}`).join(" ");
  assert.throws(() => run(rumours, find([page(text)])), /11 new names/);
});

test("a broken list is noticed", () => {
  const good = rumours[0];
  const check = (...list) => problems(list, labs);
  assert.deepEqual(check(good), []);
  assert.match(check(good, { ...good, id: "other" })[0], /twice/);
  assert.match(check({ ...good, lab: "nobody" })[0], /lab/);
  assert.match(check({ ...good, evidence: [claim, claim] })[0], /same link/);
  assert.match(check({ ...good, checked: "2026-12-01" })[0], /after the check/);
  assert.match(check({ ...good, evidence: [{ ...claim, url: "http://example.org" }] })[0], /evidence/);
  assert.match(check({ ...good, summary: " " })[0], /summary/);
});

test("models that a lab only hosts are not its own", () => {
  const models = {
    a: { id: "glm-5.4", name: "GLM-5.4", release_date: "2026-11-23", canonical_model_id: "zhipuai/glm-5.4" },
    b: { id: "other", name: "Other 1", release_date: "2026-11-23", canonical_model_id: "someone/other" },
  };
  assert.deepEqual(releasedModels({ providers: { zai: { models } } }, labs), [model("zai", "GLM-5.4", "2026-11-23")]);
});

test("every tracked lab has a family name", () => {
  const toml = readFileSync(new URL("../../crates/core/assets/labs.toml", import.meta.url), "utf8");
  const ids = [...toml.matchAll(/^id = "(.*)"/gm)].map((match) => match[1]);
  assert.deepEqual(Object.keys(families).sort(), ids.sort());
  assert.ok(sameModel("Claude 5.6 Sonnet", "Claude Sonnet 5.6"));
});
