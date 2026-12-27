// Looks for models that people are talking about and the tracker does not list.
//
//   node scripts/rumour-check.mjs            print a report
//   node scripts/rumour-check.mjs --issue    also keep the "Rumour check" issue up to date
//
// It only finds names. Somebody still reads the sources before anything goes into
// data/rumours.json: see docs/model-tracker.md.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const DAY = 24 * 60 * 60 * 1000;
/** How far back to read. Longer than a day, so that a failed run loses nothing. */
const RECENT = 7 * DAY;
/** A lab or variant that released something this recently is probably working on the next one. */
const ACTIVE = 120 * DAY;
const TITLE = "Rumour check";

/** What each lab calls its models. Every lab in labs.toml needs a line. */
export const families = {
  openai: ["GPT"],
  anthropic: ["Claude"],
  google: ["Gemini", "Gemma"],
  xai: ["Grok"],
  meta: ["Muse", "Llama"],
  deepseek: ["DeepSeek"],
  alibaba: ["Qwen"],
  mistral: ["Mistral", "Magistral", "Devstral", "Voxtral"],
  moonshotai: ["Kimi"],
  zai: ["GLM"],
  minimax: ["MiniMax"],
  cohere: ["Command"],
  nvidia: ["Nemotron"],
  xiaomi: ["MiMo"],
  stepfun: ["Step"],
};
const labOf = new Map(
  Object.entries(families).flatMap(([lab, names]) => names.map((name) => [name.toLowerCase(), lab])),
);
/** Apps that share a model family's name. */
const products = new Set("bot build cli code live network notebook os work".split(" "));

/** The same rule as `model_key` in crates/core/src/tracker.rs. */
export const modelKey = (name) => (name.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []).join(" ");
/** Looser, because people write "Claude 5.6 Sonnet" and "Kimi 3.2" for "Claude Sonnet 5.6" and "Kimi K3.2". */
const parts = (name) => (name.toLowerCase().match(/\d+(\.\d+)*|[a-z]+/g) ?? []).filter((part) => !/^[vkm]$/.test(part));

const family = [...labOf.keys()].join("|");
// "GPT-6.3 Sol", "Claude Opus 5.7", "Qwen4 Flash", "Kimi K3.2 Flash", "gemini-4-hydrogen-fast"
const pattern = new RegExp(
  `(?<![\\w-])(${family})((?:[ -][a-z]+){0,2}?)[ -]?([vkm]?)(\\d{1,2}(?:\\.\\d{1,2})?)(?![\\w.]*\\d)((?:[ -][a-z0-9]+){0,3})`,
  "gi",
);

/**
 * The versioned models that a text names. `words` are the variant names already in use. A new one
 * counts if it is capitalised, but not after the version in a `headline`, where every word can be.
 */
export function namesIn(text, words = new Set(), headline = false) {
  const found = new Map();
  for (const [all, brand, middle, letter, version, rest] of text.matchAll(pattern)) {
    const slug = all === all.toLowerCase();
    const inUse = (word) => (slug || /^[A-Z]/.test(word)) && words.has(word.toLowerCase());
    const isNew = (word) => !slug && /^[A-Z][a-z]+$/.test(word);
    const before = middle.split(/[ -]/).filter(Boolean);
    if (before.some((word) => products.has(word.toLowerCase()) || !(inUse(word) || isNew(word)))) continue;
    const after = [];
    for (const word of rest.split(/[ -]/).filter(Boolean)) {
      // A number belongs to the variant before it: "Neon 2".
      const fits = after.length ? inUse(word) || /^\d$/.test(word) : inUse(word) || (!headline && isNew(word));
      if (!fits) break;
      after.push(word);
    }
    const capital = (word) => (slug ? word[0].toUpperCase() + word.slice(1) : word);
    const start = [brand, ...before].map(capital).join(" ");
    const gap = !slug && /^-/.test(all.slice(start.length)) ? "-" : " ";
    const name = [start + gap + letter.toUpperCase() + version, ...after.map(capital)].join(" ");
    found.set(modelKey(name), { name, lab: labOf.get(brand.toLowerCase()), version: Number(version), after });
  }
  return found;
}

/** The labs' own models in the models.dev list, as crates/sources/src/parse/models.rs reads them. */
export function releasedModels(catalog, labs) {
  return labs.flatMap(({ id, owner }) =>
    Object.values(catalog.providers?.[id]?.models ?? {})
      .filter((model) => {
        const maker = (model.canonical_model_id ?? model.id).split("/");
        return maker.length === 1 || maker[0] === (owner ?? id);
      })
      .map((model) => ({ lab: id, name: model.name, released: model.release_date })),
  );
}

const versionOf = (name) => [...namesIn(name).values()][0]?.version;

/** Compares what the sources mention with what the tracker already lists. */
export function review({ mentions, rumours, released, labs, now }) {
  const since = (date) => now - Date.parse(date);
  const listed = [...released.map((model) => model.name), ...rumours.flatMap((r) => [r.name, r.released_as ?? []].flat())];
  const known = listed.map((name) => new Set(parts(name)));
  const words = new Set(known.flatMap((name) => [...name]).filter((word) => /^[a-z]{3,}$/.test(word)));
  const newest = new Map();
  for (const { lab, name } of released) {
    const version = versionOf(name);
    if (version) newest.set(lab, Math.max(version, newest.get(lab) ?? 0));
  }
  const isNew = ({ name, lab, version, after }) => {
    const own = parts(name);
    const added = after.filter((word) => /^[a-z]/i.test(word) && !words.has(word.toLowerCase()));
    // "Gemini 4" is short for a listed model, and "Grok 4.8 Artificial" is one with a stray word.
    if (known.some((other) => own.every((part) => other.has(part)))) return false;
    const rest = own.filter((part) => !added.some((word) => word.toLowerCase() === part));
    if (added.length && known.some((other) => other.size === rest.length && rest.every((part) => other.has(part))))
      return false;
    // Older models come up all the time. Far higher numbers are sizes and counts.
    const top = newest.get(lab) ?? version;
    return version >= (added.length ? Math.floor(top) : top) && version < Math.floor(top) + 2;
  };

  const missing = new Map();
  for (const { source, url, text, headline } of mentions) {
    for (const model of namesIn(text, words, headline).values()) {
      if (!isNew(model)) continue;
      const key = parts(model.name).sort().join(" ");
      const entry = missing.get(key) ?? { ...model, key, links: new Map() };
      entry.links.set(url, source);
      missing.set(key, entry);
    }
  }

  // GPT-6.3 Astra was out while Sol was still at 6.2, which said where to look.
  const behind = [];
  for (const { id, name } of labs) {
    const variants = new Map();
    for (const model of released) {
      const [found] = namesIn(model.name, words).values();
      if (model.lab !== id || found?.after.length !== 1 || !/^[a-z]+$/i.test(found.after[0])) continue;
      const previous = variants.get(found.after[0]);
      if (!previous || previous.version < found.version)
        variants.set(found.after[0], { version: found.version, released: model.released });
    }
    const top = Math.max(0, ...[...variants.values()].map((variant) => variant.version));
    const late = [...variants].filter(([, v]) => v.version < top && since(v.released) < ACTIVE);
    if (late.length) behind.push({ lab: name, top, late: late.map(([word, v]) => `${word} (${v.version})`) });
  }

  const keys = new Set(released.map((model) => `${model.lab}/${modelKey(model.name)}`));
  const open = rumours.filter((r) => ![r.name, r.released_as ?? r.name].some((n) => keys.has(`${r.lab}/${modelKey(n)}`)));
  const quiet = labs.filter(
    ({ id }) =>
      !open.some((rumour) => rumour.lab === id) &&
      released.some((model) => model.lab === id && since(model.released) < ACTIVE),
  );
  return {
    missing: [...missing.values()].sort((a, b) => b.links.size - a.links.size || a.name.localeCompare(b.name)),
    behind,
    quiet: quiet.map((lab) => lab.name),
    recheck: open.filter((rumour) => since(rumour.checked) > RECENT).map((rumour) => rumour.name),
  };
}

export function report({ missing, behind, quiet, recheck }, labs, failed) {
  const labName = new Map(labs.map((lab) => [lab.id, lab.name]));
  const section = (title, note, lines) => (lines.length ? [`## ${title}`, note, lines.map((l) => `- ${l}`).join("\n")] : []);
  return [
    "Names from public pages that the model tracker does not list. A name here is not evidence: read the source, then follow [the rules](https://github.com/diffwire/diffwire/blob/main/docs/model-tracker.md).",
    ...section(
      "Not in the tracker",
      "Rumoured, or released and not on models.dev yet.",
      missing.map(({ name, lab, version, links }) => {
        const about = ([url]) => Number(url.includes(String(version).replace(".", "-")));
        const shown = [...links].sort((a, b) => about(b) - about(a)).slice(0, 3).map(([url, source]) => `[${source}](${url})`);
        return `**${name}** (${labName.get(lab)}): ${shown.join(", ")}`;
      }),
    ),
    ...section(
      "Worth a search",
      "These variants are behind the newest version from the same lab. That alone is not a rumour.",
      behind.map(({ lab, top, late }) => `${lab} is at ${top}: ${late.join(", ")}`),
    ),
    ...section("Labs with no rumours", "Active labs with nothing rumoured in the tracker.", quiet),
    ...section("Check again", "Nobody has looked for news in the last week.", recheck),
    ...section("Could not be read", "These sources failed this time.", failed),
  ].join("\n\n");
}

async function get(url, headers = {}) {
  const response = await fetch(url, {
    headers: { "user-agent": "diffwire-rumour-check", ...headers },
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.text();
}

const entities = { amp: "&", lt: "<", gt: ">", quot: '"', nbsp: " " };
const plain = (html) =>
  html
    .replace(/<(script|style)\b.*?<\/\1>/gis, " ")
    .replace(/<[^>]+>/g, "\n")
    .replace(/&(\w+);/g, (all, name) => entities[name] ?? all)
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)));

/** Each source gives the texts it published recently, with a link for each. */
const sources = {
  async TestingCatalog(now) {
    const feed = await get("https://www.testingcatalog.com/rss/");
    const links = feed
      .split("<item>")
      .slice(1)
      .filter((item) => now - Date.parse(item.match(/<pubDate>([^<]+)/)?.[1]) < RECENT)
      .map((item) => item.match(/<link>(https:\/\/www\.testingcatalog\.com\/[\w-]+\/)/)?.[1])
      .filter(Boolean);
    const found = [];
    // One at a time: it is a small site. The feed leaves out the text, where the names are.
    for (const url of links) {
      const page = await get(url);
      found.push({ url, text: plain(page.match(/<article\b.*?<\/article>/is)?.[0] ?? page) });
    }
    return found;
  },
  async LobeBase() {
    const sitemap = await get("https://lobebase.com/sitemap.xml");
    const slugs = new Set([...sitemap.matchAll(/https:\/\/lobebase\.com\/upcoming\/([\w.-]+)/g)].map((m) => m[1]));
    return [...slugs].map((slug) => ({ url: `https://lobebase.com/upcoming/${slug}`, text: slug }));
  },
  async "Hacker News"(now) {
    const after = Math.floor((now - RECENT) / 1000);
    const pages = await Promise.all(
      Object.values(families).flat().map((name) =>
        get(`https://hn.algolia.com/api/v1/search_by_date?tags=story&hitsPerPage=100&query=${name}&numericFilters=created_at_i%3E${after}`),
      ),
    );
    return pages.flatMap((page) =>
      JSON.parse(page).hits.map((hit) => ({ url: `https://news.ycombinator.com/item?id=${hit.objectID}`, text: hit.title ?? "", headline: true })),
    );
  },
  // Support for an open model often lands here before the model does.
  async GitHub(now) {
    const token = process.env.GH_TOKEN;
    const after = new Date(now - RECENT).toISOString().slice(0, 10);
    const repos = ["huggingface/transformers", "vllm-project/vllm", "ggml-org/llama.cpp", "sgl-project/sglang"];
    const query = encodeURIComponent(`${repos.map((repo) => `repo:${repo}`).join(" ")} is:pr created:>=${after} model in:title`);
    const page = await get(
      `https://api.github.com/search/issues?per_page=100&q=${query}`,
      token ? { authorization: `Bearer ${token}` } : {},
    );
    return JSON.parse(page).items.map((item) => ({ url: item.html_url, text: item.title, headline: true }));
  },
};

function readLabs() {
  const text = readFileSync(join(root, "crates/core/assets/labs.toml"), "utf8");
  return text.split("[[labs]]").slice(1).map((block) =>
    Object.fromEntries([...block.matchAll(/^(\w+) = "(.*)"/gm)].map(([, key, value]) => [key, value])),
  );
}

/** Rewrites one issue, and comments only when a name is new, so that it notifies people once. */
function updateIssue(body, missing) {
  const gh = (args, input) => execFileSync("gh", args, { cwd: root, encoding: "utf8", input });
  const marker = (keys) => `<!-- names: ${keys.join("|")} -->`;
  const text = `${body}\n\n${marker(missing.map((model) => model.key))}\n`;
  const issues = JSON.parse(gh(["issue", "list", "--state", "all", "--author", "app/github-actions", "--search", `"${TITLE}" in:title`, "--json", "number,title,body"]));
  const issue = issues.find((item) => item.title === TITLE);
  if (!issue) return void gh(["issue", "create", "--title", TITLE, "--body-file", "-"], text);
  const seen = new Set(issue.body.match(/<!-- names: (.*) -->/)?.[1].split("|"));
  const fresh = missing.filter((model) => !seen.has(model.key));
  gh(["issue", "edit", String(issue.number), "--body-file", "-"], text);
  if (fresh.length)
    gh(["issue", "comment", String(issue.number), "--body-file", "-"], `New: ${fresh.map((model) => model.name).join(", ")}`);
}

async function main() {
  const now = Date.now();
  const labs = readLabs();
  const { rumours } = JSON.parse(readFileSync(join(root, "data/rumours.json"), "utf8"));
  const names = Object.keys(sources);
  const [catalog, ...results] = await Promise.allSettled([
    get("https://models.dev/catalog.json").then(JSON.parse),
    ...names.map((name) => sources[name](now)),
  ]);
  // Without the released models, every one of them would look like a rumour.
  if (catalog.status === "rejected") throw catalog.reason;
  const released = releasedModels(catalog.value, labs);
  if (!released.length) throw new Error("models.dev lists no models");
  const mentions = results.flatMap((result, i) =>
    result.status === "fulfilled" ? result.value.map((item) => ({ ...item, source: names[i] })) : [],
  );
  const failed = names.filter((_, i) => results[i].status === "rejected" || !results[i].value.length);
  if (failed.length === names.length) throw new Error("No source could be read");
  const found = review({ mentions, rumours, released, labs, now });
  const body = report(found, labs, failed);
  console.log(body);
  if (process.argv.includes("--issue")) updateIssue(body, found.missing);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
