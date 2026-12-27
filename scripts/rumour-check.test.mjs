import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { families, namesIn, releasedModels, report, review } from "./rumour-check.mjs";

const now = Date.parse("2026-12-27T12:00:00Z");
const labs = [
  { id: "openai", name: "OpenAI" },
  { id: "google", name: "Google" },
  { id: "moonshotai", name: "Moonshot AI" },
  { id: "zai", name: "Z.ai", owner: "zhipuai" },
];
const model = (lab, name, released) => ({ lab, name, released });
const released = [
  model("openai", "GPT-6.3 Astra", "2026-12-11"),
  model("openai", "GPT-6.2 Astra", "2026-11-17"),
  model("openai", "GPT-6.2 Sol", "2026-11-17"),
  model("openai", "GPT-6 Luna", "2026-09-22"),
  model("openai", "GPT-5 Nano", "2025-08-07"),
  model("google", "Gemini 4 Neon", "2026-11-18"),
  model("google", "Gemini 4 Hydrogen", "2026-11-12"),
  model("google", "Gemini 3.8 Flash Fast", "2026-09-02"),
  model("moonshotai", "Kimi K3.1 Pro", "2026-10-23"),
];
const rumour = (lab, name, checked = "2026-12-27") => ({ lab, name, checked });
const rumours = [rumour("google", "Gemini 4 Neon 2")];
const check = (text, extra = {}) =>
  review({ mentions: [{ source: "Page", url: "https://example.org/a", text, ...extra }], rumours, released, labs, now });
const missing = (text, extra) => check(text, extra).missing.map((found) => found.name);

test("the GPT-6.3 Sol rumour that was missed is found", () => {
  assert.deepEqual(missing("AiBattle estimates that GPT-6.3 Sol should score around 170 to 171."), ["GPT-6.3 Sol"]);
  assert.deepEqual(missing("gpt-6.3-sol"), ["Gpt 6.3 Sol"]);
  const { behind, quiet } = check("");
  assert.deepEqual(behind[0], { lab: "OpenAI", top: 6.3, late: ["Sol (6.2)", "Luna (6)"] });
  assert.deepEqual(quiet, ["OpenAI", "Moonshot AI"]);
});

test("a variant nobody has used before is found in running text", () => {
  assert.deepEqual(missing("The name Gemini 4 Krypton is in a test file."), ["Gemini 4 Krypton"]);
  assert.deepEqual(missing("Gemini 4 Hydrogen Fast and gemini-4-neon-3 were seen."), ["Gemini 4 Hydrogen Fast", "Gemini 4 Neon 3"]);
  assert.deepEqual(missing("Gemini 4 Disables Safeguards", { headline: true }), []);
});

test("listed models are left out however they are written", () => {
  for (const text of ["GPT 6.3 Astra", "gpt-6.3-astra", "Gemini 4", "Neon Gemini 4 Neon 2", "Kimi 3.1 Pro", "Gemini 4 Neon Leaks early"])
    assert.deepEqual(missing(text), [], text);
});

test("old versions, sizes and apps are not new models", () => {
  for (const text of ["GPT-4.1 is retired", "Kimi 15 times faster", "GPT-6.30.1", "Gemini Notebook 5", "MyGPT-7"])
    assert.deepEqual(missing(text), [], text);
});

test("one model is reported once with every page that names it", () => {
  const mentions = ["Kimi K3.2 Flash", "Kimi 3.2 Flash"].map((text, i) => ({ source: "Page", url: `https://example.org/${i}`, text }));
  const found = review({ mentions, rumours, released, labs, now });
  assert.equal(found.missing.length, 1);
  assert.match(report(found, labs, ["LobeBase"]), /\*\*Kimi K3\.2 Flash\*\* \(Moonshot AI\): \[Page\].*\[Page\][\s\S]*- LobeBase/);
});

test("a rumour is due another look after a week, unless it is settled", () => {
  const old = [rumour("google", "Gemini 5", "2026-12-01"), rumour("google", "Gemini 4 Neon", "2026-10-01")];
  assert.deepEqual(review({ mentions: [], rumours: old, released, labs, now }).recheck, ["Gemini 5"]);
});

test("models that a lab only hosts are not its own", () => {
  const models = {
    a: { id: "glm-5.4", name: "GLM-5.4", release_date: "2026-11-23", canonical_model_id: "zhipuai/glm-5.4" },
    b: { id: "other", name: "Other 1", release_date: "2026-11-23", canonical_model_id: "someone/other" },
  };
  assert.deepEqual(releasedModels({ providers: { zai: { models } } }, labs), [model("zai", "GLM-5.4", "2026-11-23")]);
});

test("every tracked lab has a family name", () => {
  const toml = readFileSync(new URL("../crates/core/assets/labs.toml", import.meta.url), "utf8");
  const ids = [...toml.matchAll(/^id = "(.*)"/gm)].map((match) => match[1]);
  assert.deepEqual(Object.keys(families).sort(), ids.sort());
  assert.equal([...namesIn("Claude Opus 5.7").values()][0].lab, "anthropic");
});
