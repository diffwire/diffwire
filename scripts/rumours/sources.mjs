// Reads the pages that rumours come from. None of them needs a key.
import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { families } from "./names.mjs";

const DAY = 24 * 60 * 60 * 1000;
/** How far back to read. Runs overlap, so a failed one loses nothing. */
const RECENT = 7 * DAY;
/** Pages also embed old posts, about models that are long out. */
const RECENT_POST = 60 * DAY;

/** Where labs publish their news. */
const newsFeeds = {
  openai: ["https://openai.com/news/rss.xml"],
  google: ["https://deepmind.google/blog/rss.xml", "https://blog.google/rss/"],
  mistral: ["https://mistral.ai/rss.xml"],
  nvidia: ["https://nvidianews.nvidia.com/releases.xml", "https://blogs.nvidia.com/feed/"],
};
/** People and accounts that speak for a lab on X. Other sites embed their posts. */
const speakers = {
  openai: ["OpenAI", "OpenAIDevs", "sama", "thsottiaux"],
  anthropic: ["AnthropicAI", "claudeai"],
  google: ["Google", "GoogleDeepMind", "GeminiApp", "sundarpichai", "demishassabis", "OfficialLoganK"],
  xai: ["elonmusk", "xai"],
  meta: ["AIatMeta"],
  deepseek: ["deepseek_ai"],
  alibaba: ["Alibaba_Qwen"],
  mistral: ["MistralAI"],
  moonshotai: ["Kimi_Moonshot"],
  zai: ["Zai_org"],
  minimax: ["MiniMax_AI"],
  cohere: ["cohere"],
  nvidia: ["nvidia", "NVIDIAAI"],
};
/** Code that labs publish and that lists their own models. */
const repositories = {
  openai: ["openai/codex", "openai/openai-python"],
  anthropic: ["anthropics/anthropic-sdk-python", "anthropics/claude-code"],
  google: ["google-gemini/gemini-cli", "googleapis/python-genai"],
  xai: ["xai-org/xai-sdk-python"],
  alibaba: ["QwenLM/qwen-code"],
  mistral: ["mistralai/mistral-vibe"],
  moonshotai: ["MoonshotAI/kimi-cli"],
};
/** Tools that run open models. Support for a new one can arrive before it does. */
const runners = ["huggingface/transformers", "vllm-project/vllm", "ggml-org/llama.cpp", "sgl-project/sglang"];
const huggingFace = {
  google: "google",
  meta: "meta-llama",
  deepseek: "deepseek-ai",
  alibaba: "Qwen",
  mistral: "mistralai",
  moonshotai: "moonshotai",
  zai: "zai-org",
  minimax: "MiniMaxAI",
  cohere: "CohereLabs",
  nvidia: "nvidia",
  xiaomi: "XiaomiMiMo",
  stepfun: "stepfun-ai",
};

async function get(url, headers = {}) {
  const response = await fetch(url, {
    headers: { "user-agent": "diffwire-rumours", ...headers },
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`HTTP ${response.status} from ${url}`);
  return response.text();
}
const getJson = async (url, headers) => JSON.parse(await get(url, headers));
export const day = (time) => new Date(time).toISOString().slice(0, 10);

const entities = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " ", rsquo: "’", ldquo: "“", rdquo: "”" };
export const plain = (html) =>
  html
    .replace(/<!\[CDATA\[(.*?)\]\]>/gs, "$1")
    .replace(/<(script|style|svg)\b.*?<\/\1>/gis, " ")
    .replace(/<\/?(a|b|strong|em|i|span|code)\b[^>]*>/gi, "")
    .replace(/<[^>]+>/g, "\n")
    .replace(/&#x([\da-f]+);/gi, (_, code) => String.fromCodePoint(parseInt(code, 16)))
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(Number(code)))
    .replace(/&(\w+);/g, (all, name) => entities[name] ?? all);
export const sentences = (text) =>
  text
    .split(/\n+|(?<=[.!?]["”]?)\s+/)
    .map((sentence) => sentence.replace(/\s+/g, " ").trim())
    .filter(Boolean);

export function feedItems(feed, now) {
  const field = (item, name) => plain(item.match(new RegExp(`<${name}\\b[^>]*>(.*?)</${name}>`, "s"))?.[1] ?? "").trim();
  return feed
    .split(/<item\b/)
    .slice(1)
    .map((item) => ({ title: field(item, "title"), url: field(item, "link"), date: Date.parse(field(item, "pubDate")) }))
    .filter(({ url, date }) => url.startsWith("https://") && date <= now && now - date < RECENT);
}

/** The posts from X that a page embeds, with the lab for the people who speak for one. */
export function embeddedPosts(html) {
  return [...html.matchAll(/<blockquote class="twitter-tweet".*?<\/blockquote>/gs)].flatMap(([quote]) => {
    const post = quote.match(/<p\b[^>]*>(.*?)<\/p>/s)?.[1];
    const link = quote.slice(quote.lastIndexOf("</p>")).match(/— (.*?) \(@\w+\) <a href="https:\/\/(?:x|twitter)\.com\/(\w+)\/status\/(\d+)[^>]*>([^<]+)</s);
    if (!post || !link) return [];
    const [, who, handle, id, date] = link;
    const lab = Object.keys(speakers).find((key) => speakers[key].some((name) => name.toLowerCase() === handle.toLowerCase()));
    const url = `https://x.com/${handle}/status/${id}`;
    const text = plain(post.replace(/<br\s*\/?>/g, "\n")).replace(/\s*(https:\/\/t\.co|pic\.twitter\.com)\/\w+/g, "");
    return [{ lab, who: plain(who), text, date: day(`${date} UTC`), url }];
  });
}

const main = (html) => html.match(/<article\b.*?<\/article>/is)?.[0] ?? html.match(/<main\b.*?<\/main>/is)?.[0] ?? html;

/** What the tasks that worked found. One broken site does not hide the others. */
async function gather(tasks) {
  const results = await Promise.allSettled(tasks);
  const failed = results.filter((result) => result.status === "rejected");
  for (const { reason } of failed) console.error(String(reason));
  if (failed.length === results.length) throw new Error("Nothing could be read");
  return results.flatMap((result) => result.value ?? []);
}

/** One page at a time for each site: some of them are small. */
async function inTurn(items, read) {
  const found = [];
  for (const item of items) found.push(...(await read(item)));
  return found;
}

/**
 * Each source gives what it read as `{ kind, lab, who, title, text, date, url }`. `lab` limits an
 * official source to the lab's own models.
 */
export const sources = {
  async TestingCatalog(now) {
    const items = feedItems(await get("https://www.testingcatalog.com/rss/"), now);
    const titles = new Set(items.map((item) => item.title));
    return inTurn(items, async ({ title, url, date }) => {
      const page = main(await get(url));
      const posts = embeddedPosts(page).filter((post) => post.lab && now - Date.parse(post.date) < RECENT_POST);
      const text = plain(page.replace(/<blockquote\b.*?<\/blockquote>/gs, "\n"));
      // The page ends with links to other articles, which are read on their own.
      const own = text.split("\n").filter((line) => line.trim() === title || !titles.has(line.trim()));
      return [
        { kind: "claim", who: "TestingCatalog", title, text: own.join("\n"), date: day(date), url },
        ...posts.map((post) => ({ kind: "official", title: "", ...post })),
      ];
    });
  },
  async LobeBase(now) {
    const sitemap = await get("https://lobebase.com/sitemap.xml");
    const slugs = new Set([...sitemap.matchAll(/https:\/\/lobebase\.com\/upcoming\/([\w.-]+)/g)].map((match) => match[1]));
    return [...slugs].map((slug) => ({
      kind: "claim",
      who: "LobeBase",
      title: "",
      text: slug,
      date: day(now),
      url: `https://lobebase.com/upcoming/${slug}`,
    }));
  },
  async "Lab news"(now) {
    const labs = Object.entries(newsFeeds).flatMap(([lab, urls]) => urls.map((url) => ({ lab, url })));
    return gather(
      labs.map(async ({ lab, url }) =>
        inTurn(feedItems(await get(url), now), async ({ title, url, date }) => {
          const text = plain(main(await get(url)));
          return [{ kind: "official", lab, title, text, date: day(date), url }];
        }),
      ),
    );
  },
  async "Lab code"(now) {
    const folder = await mkdtemp(join(tmpdir(), "rumours-"));
    const run = promisify(execFile);
    const read = async (lab, name) => {
      const checkout = join(folder, name.replace("/", "-"));
      const git = async (...args) => (await run("git", args, { maxBuffer: 2 ** 28, timeout: 120_000, windowsHide: true })).stdout;
      await git("clone", "-q", "--depth=1", "--no-checkout", `https://github.com/${name}`, checkout);
      const commit = (await git("-C", checkout, "rev-parse", "HEAD")).trim();
      return (await codeLines(checkout, git, families[lab])).map(({ path, line, text }) => ({
        kind: "sighting",
        lab,
        title: "",
        text,
        repository: name,
        date: day(now),
        url: `https://github.com/${name}/blob/${commit}/${path}#L${line}`,
      }));
    };
    try {
      return await gather(Object.entries(repositories).flatMap(([lab, names]) => names.map((name) => read(lab, name))));
    } finally {
      await rm(folder, { recursive: true, force: true, maxRetries: 3 });
    }
  },
  async "Model runners"(now) {
    const token = process.env.GH_TOKEN;
    const where = runners.map((name) => `repo:${name}`).join(" ");
    const query = encodeURIComponent(`${where} is:pr created:>=${day(now - RECENT)} model in:title`);
    const page = await getJson(
      `https://api.github.com/search/issues?per_page=100&q=${query}`,
      token ? { authorization: `Bearer ${token}` } : {},
    );
    return page.items
      .filter((item) => /\b(add|support|new model)\b/i.test(item.title))
      .map((item) => ({
        kind: "claim",
        who: `A pull request to ${item.repository_url.split("/").pop()}`,
        title: item.title,
        text: "",
        date: day(item.created_at),
        url: item.html_url,
      }));
  },
};

/** Tests and examples hold made-up names: Codex had "gpt-6.3-sol" next to "gpt-99-test". */
export const isInvented = (path) =>
  /(^|[/_.-])(tests?|testdata|specs?|fixtures?|mocks?|examples?|snapshots?|evals?|benchmarks?|cassettes?)([/_.-]|$)/i.test(path);

/** Names in comments are often examples, such as "@qwen-5.1 stays whole". */
export const isComment = (path, text) => !/\.(md|mdx|rst|txt)$/i.test(path) && /^\s*(\/\/|\/?\*|#|<!--|--|""")/.test(text);

async function codeLines(checkout, git, names) {
  const search = `(${names.join("|")})[ -]?[a-z]*[ -]?[vkm]?[0-9]`;
  // git grep fails when nothing matches.
  const output = await git("-C", checkout, "grep", "-nIiE", search, "HEAD").catch(() => "");
  const lines = output.split("\n").flatMap((entry) => {
    const [, path, line, text] = entry.match(/^HEAD:(.+?):(\d+):(.*)$/) ?? [];
    return path && !isInvented(path) && !isComment(path, text) && text.length < 2000 ? [{ path, line: Number(line), text }] : [];
  });
  // Rust keeps tests at the end of the file they test.
  const testsFrom = new Map();
  for (const path of new Set(lines.map((line) => line.path).filter((path) => path.endsWith(".rs")))) {
    const rows = (await git("-C", checkout, "show", `HEAD:${path}`)).split("\n");
    const start = rows.findIndex((row) => row.includes("#[cfg(test)]"));
    if (start >= 0) testsFrom.set(path, start);
  }
  return lines.filter(({ path, line }) => line <= (testsFrom.get(path) ?? Infinity));
}

/** The labs' own models on models.dev, as crates/sources/src/parse/models.rs reads them. */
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

export const modelsDev = async (labs) => releasedModels(await getJson("https://models.dev/catalog.json"), labs);

/** More names of models that are out. models.dev can be days behind. */
export async function alsoOut() {
  const [router, ...uploads] = await Promise.all([
    getJson("https://openrouter.ai/api/v1/models"),
    ...Object.values(huggingFace).map((author) =>
      getJson(`https://huggingface.co/api/models?author=${author}&sort=createdAt&direction=-1&limit=200`),
    ),
  ]);
  return [...router.data.map((model) => model.name), ...uploads.flat().map((model) => model.id.split("/")[1])];
}
