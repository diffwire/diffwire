// Keeps the published list of rumours up to date by itself.
//
//   node scripts/rumours/update.mjs <folder>
//
// The folder is a checkout of the `ci/rumours` branch, with rumours.json and state.json. The rules are
// in docs/model-tracker.md.
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { namesIn, parts, sameModel, styled } from "./names.mjs";
import { alsoOut, day, modelsDev, sentences, sources } from "./sources.mjs";

const DAY = 24 * 60 * 60 * 1000;
/** Days without a mention before a rumour is dropped. */
const FORGOTTEN = { weak: 60, other: 180 };
/** More new names than this in one run means that a page changed and is being misread. */
const TOO_MANY = 10;
const MAX_EVIDENCE = 6;

const future =
  /\b(coming|soon|upcoming|shortly|will|next (week|month|year)|later this|in training|(early|late|mid) 20\d\d|(releas|launch|arriv|finish)(es|ing)|follow)\b/i;
const present = /\b(available|today|introducing|now|rolling out|not|never|won['’]t|no plans|retir\w*|deprecat\w*)\b/i;
const launch = /\b(launch\w*|releas\w*|introduc\w*|debuts?|unveil\w*|ships?|rolls? out|available|adds?)\b/i;
const early = /\b(prepar\w*|ahead|before|may|might|could|soon|test\w*|upcoming|leak\w*|plans?|reportedly|teas\w*|hints?|expected|will)\b/i;

const rank = { claim: 1, report: 1, sighting: 2, official: 3 };
const best = (rumour) => Math.max(...rumour.evidence.map((item) => rank[item.kind] ?? 0));
const quote = (text) => `“${text.length > 220 ? text.slice(0, 217).replace(/\s+\S*$/, "") + "…" : text}”`;

function summary({ kind, who }, lab) {
  if (kind === "official") return `${lab} has said that it is coming.`;
  if (kind === "sighting") return `The name is in code that ${lab} published. No announcement has been found.`;
  return `Named by ${who[0] === "A" ? who[0].toLowerCase() + who.slice(1) : who}. No announcement from ${lab} has been found.`;
}

/** What the pages say about models that are not out, as evidence for each. */
export function findRumours({ pages, rumours, released, out, labs }) {
  const labName = new Map(labs.map((lab) => [lab.id, lab.name]));
  const listed = [...released.map((model) => model.name), ...rumours.flatMap((rumour) => [rumour.name, rumour.released_as ?? []].flat())];
  const words = new Set(listed.flatMap(parts).filter((word) => /^[a-z]{3,}$/.test(word)));
  const newest = new Map();
  for (const { lab, name } of released)
    for (const { version } of namesIn(name)) newest.set(lab, Math.max(version, newest.get(lab) ?? 0));

  // A page about a launch says that a model is out before the lists do.
  const launched = pages
    .filter(({ title, kind }) => title && (kind === "official" ? !future.test(title) : launch.test(title) && !early.test(title)))
    .flatMap(({ title }) => namesIn(title, words, true).map((model) => styled(model, released)));
  const isOut = [...released.map((model) => model.name), ...out, ...launched].map((name) => new Set(parts(name)));
  const known = [...isOut, ...rumours.map((rumour) => new Set(parts(rumour.name)))];
  const covers = (list, own) => list.some((other) => own.every((part) => other.has(part)));

  const added = (model) => [...model.before, ...model.after].map((word) => word.toLowerCase()).filter((word) => /^[a-z]/.test(word) && !words.has(word));
  const hasStrayWord = (model, name, others) => {
    const extra = added(model);
    const rest = parts(name).filter((part) => !extra.includes(part));
    return extra.length > 0 && others.some((other) => other.size === rest.length && rest.every((part) => other.has(part)));
  };

  const accept = (model, name, kind) => {
    const own = parts(name);
    if (covers(isOut, own)) return false;
    if (rumours.some((rumour) => sameModel(rumour.name, name))) return true;
    // "Gemini 4" is short for a listed model, and "Grok 4.8 Artificial" is one with a stray word.
    if (covers(known, own) || hasStrayWord(model, name, known)) return false;
    // Older models come up all the time. Far higher numbers are sizes, counts and jokes.
    const top = newest.get(model.lab);
    if (top === undefined) return false;
    return model.version >= (kind === "official" ? Math.floor(top) : top) && model.version < Math.floor(top) + 2;
  };

  const found = [];
  for (const page of pages) {
    const add = (model, text) => {
      const name = styled(model, released);
      if ((page.lab && page.lab !== model.lab) || !accept(model, name, page.kind)) return;
      if (found.some((item) => sameModel(item.name, name) && item.evidence.url === page.url)) return;
      const who = page.who ?? labName.get(model.lab);
      found.push({ model, lab: model.lab, name, evidence: { kind: page.kind, who, text, date: page.date, url: page.url } });
    };
    if (page.kind === "official") {
      for (const sentence of sentences(page.text))
        if (future.test(sentence) && !present.test(sentence)) for (const model of namesIn(sentence, words)) add(model, quote(sentence));
    } else if (page.kind === "sighting") {
      for (const model of namesIn(page.text, words, true)) add(model, `The name is in the code of ${page.repository}.`);
    } else {
      const text = page.title ? `Named it in ${quote(page.title)}.` : "Lists it as an upcoming model.";
      for (const model of [...namesIn(page.title, words, true), ...sentences(page.text).flatMap((s) => namesIn(s, words))]) add(model, text);
    }
  }
  const names = found.map((item) => new Set(parts(item.name)));
  return found.filter(({ model, name }) => !hasStrayWord(model, name, names)).map(({ model, ...item }) => item);
}

const isDay = (date) => /^\d{4}-\d\d-\d\d$/.test(date) && !Number.isNaN(Date.parse(date));
const isEvidence = ({ who, text, date, url }) =>
  Boolean(who?.trim() && text?.trim()) && isDay(date) && URL.canParse(url) && url.startsWith("https://");

/** What is wrong with a list. The app skips a broken entry. */
export function problems(rumours, labs) {
  const found = [];
  rumours.forEach((rumour, i) => {
    const { id, lab, name, summary, expected, checked, evidence } = rumour;
    const wrong = (text) => found.push(`${id ?? `Entry ${i + 1}`}: ${text}`);
    if (![id, name, summary].every((text) => text?.trim())) return wrong("no id, name or summary");
    if (!labs.some((item) => item.id === lab)) wrong("unknown lab");
    if (rumours.slice(0, i).some((other) => other.id === id || (other.name && sameModel(other.name, name)))) wrong("listed twice");
    if (!isDay(checked)) wrong("no valid checked date");
    if (expected && !(expected.text?.trim() && expected.who?.trim() && (expected.by == null || isDay(expected.by)))) wrong("bad expected date");
    if (!evidence?.length || !evidence.every((item) => isEvidence(item) && ["official", "sighting", "report", "claim", "denial"].includes(item.kind)))
      return wrong("bad evidence");
    if (new Set(evidence.map((item) => item.url)).size < evidence.length) wrong("the same link twice");
    if (evidence.some((item) => item.date > checked)) wrong("evidence from after the check");
  });
  return found;
}

/**
 * The next list and state. `state.added` holds every name that was ever listed, so an entry that
 * somebody deleted stays deleted. `state.mentioned` holds the last day a source named a rumour.
 */
export function update({ rumours, state, found, released, labs, now, canAdd = true }) {
  const today = day(now);
  const labName = new Map(labs.map((lab) => [lab.id, lab.name]));
  const isReleased = (rumour) =>
    released.some((model) => model.lab === rumour.lab && [rumour.released_as ?? rumour.name, rumour.name].some((name) => sameModel(name, model.name)));
  let added = [...new Set([...state.added, ...rumours.map((rumour) => rumour.name)])];
  const mentioned = { ...state.mentioned };
  const next = structuredClone(rumours);
  const log = [];

  // The best evidence comes first, so that it sets a new entry's summary.
  const ordered = found.filter((item) => isEvidence(item.evidence)).sort((a, b) => rank[b.evidence.kind] - rank[a.evidence.kind]);
  let count = 0;
  for (const { lab, name, evidence } of ordered) {
    const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
    const rumour = next.find((item) => item.lab === lab && sameModel(item.name, name));
    if (!rumour) {
      if (!canAdd || added.some((other) => sameModel(other, name))) continue;
      count += 1;
      next.push({ id, lab, name, summary: summary(evidence, labName.get(lab)), expected: null, checked: today, evidence: [evidence] });
      added.push(name);
      mentioned[id] = today;
      log.push(`Added ${name} (${evidence.kind}: ${evidence.url})`);
      continue;
    }
    if (isReleased(rumour)) continue;
    mentioned[rumour.id] = today;
    if (rumour.evidence.some((item) => item.url === evidence.url)) continue;
    const better = rank[evidence.kind] > best(rumour);
    // Sites repeat each other, so another claim adds nothing. The lab's own words are news.
    const latest = rumour.evidence.filter((item) => item.kind === "official").map((item) => item.date).sort().at(-1);
    const news = evidence.kind === "official" && evidence.date > (latest ?? "") && rumour.evidence.length < MAX_EVIDENCE;
    if (!better && !news) continue;
    rumour.evidence.unshift(evidence);
    if (better) rumour.summary = summary(evidence, labName.get(lab));
    log.push(`New evidence for ${rumour.name} (${evidence.kind}: ${evidence.url})`);
  }
  if (count > TOO_MANY) throw new Error(`${count} new names in one run:\n${log.join("\n")}`);

  const kept = next.filter((rumour) => {
    if (isReleased(rumour)) return true;
    const last = [mentioned[rumour.id] ?? "", ...rumour.evidence.map((item) => item.date)].sort().at(-1);
    const limit = best(rumour) > 1 ? FORGOTTEN.other : FORGOTTEN.weak;
    if (last >= day(now - limit * DAY) || (rumour.expected?.by ?? "") >= today) {
      rumour.checked = today;
      return true;
    }
    // It may come back if somebody names it again.
    added = added.filter((name) => !sameModel(name, rumour.name));
    log.push(`Dropped ${rumour.name}, last mentioned on ${last}`);
    return false;
  });
  const ids = new Set(kept.map((rumour) => rumour.id));
  const current = Object.fromEntries(Object.entries(mentioned).filter(([id]) => ids.has(id)));
  return { rumours: kept, state: { added: added.sort(), mentioned: current }, log };
}

function readLabs() {
  const file = join(dirname(fileURLToPath(import.meta.url)), "../../crates/core/assets/labs.toml");
  const blocks = readFileSync(file, "utf8").split("[[labs]]").slice(1);
  return blocks.map((block) => Object.fromEntries([...block.matchAll(/^(\w+) = "(.*)"/gm)].map(([, key, value]) => [key, value])));
}

async function main(folder) {
  const now = Date.now();
  const labs = readLabs();
  const read = (name) => JSON.parse(readFileSync(join(folder, name), "utf8"));
  const { rumours } = read("rumours.json");
  const broken = problems(rumours, labs);
  if (broken.length) throw new Error(`rumours.json needs a fix:\n${broken.join("\n")}`);
  const names = Object.keys(sources);
  const [released, out, ...results] = await Promise.allSettled([modelsDev(labs), alsoOut(), ...names.map((name) => sources[name](now))]);
  if (released.status === "rejected") throw released.reason;
  if (!released.value.length) throw new Error("models.dev lists no models");
  const failed = names.filter((_, i) => results[i].status === "rejected");
  for (const result of [out, ...results]) if (result.status === "rejected") console.error(String(result.reason));
  if (failed.length > names.length / 2) throw new Error(`Could not read ${failed.join(", ")}`);

  const pages = results.flatMap((result) => result.value ?? []);
  const found = findRumours({ pages, rumours, released: released.value, out: out.value ?? [], labs });
  // Without the other lists, a model that came out this week would look like a rumour.
  const canAdd = out.status === "fulfilled";
  const next = update({ rumours, state: read("state.json"), found, released: released.value, labs, now, canAdd });
  const wrong = problems(next.rumours, labs);
  if (wrong.length) throw new Error(`The new list would be broken:\n${wrong.join("\n")}`);
  const write = (name, value) => writeFileSync(join(folder, name), JSON.stringify(value, null, 2) + "\n");
  write("rumours.json", { rumours: next.rumours });
  write("state.json", next.state);
  const text = [...next.log, ...failed.map((name) => `Could not read ${name}`)].map((line) => `- ${line}`).join("\n") || "No news";
  console.log(text);
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, text + "\n");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (!process.argv[2]) throw new Error("Usage: node scripts/rumours/update.mjs <folder>");
  await main(process.argv[2]);
}
