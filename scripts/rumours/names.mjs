// Finds the names of AI models in text.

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
const brands = new Map(
  Object.entries(families).flatMap(([lab, names]) => names.map((name) => [name.toLowerCase(), { lab, name }])),
);
/** Apps that share a model family's name. */
const products = new Set("bot build cli code live network notebook os work".split(" "));

// "GPT-6.3 Sol", "Claude Opus 5.7", "Qwen4 Flash", "Kimi K3.2 Flash", "gemini-4-hydrogen-fast"
const pattern = new RegExp(
  `(?<![\\w-])(${[...brands.keys()].join("|")})((?:[ -][a-z]+){0,2}?)([ -]?)([vkm]?)(\\d{1,2}(?:\\.\\d{1,2})?)(?![\\w.]*\\d)(?=((?:[ -][a-z0-9]+){0,3}))`,
  "gi",
);

/** What tells models apart, whatever the order: "Claude 5.6 Sonnet" is "Claude Sonnet 5.6", and 5.0 is 5. */
export const parts = (name) =>
  (name.toLowerCase().match(/\d+(\.\d+)*|[a-z]+/g) ?? [])
    .filter((part) => !/^[vkm]$/.test(part))
    .map((part) => part.replace(/^(\d+)\.0$/, "$1"));
export const sameModel = (a, b) => parts(a).sort().join() === parts(b).sort().join();

/**
 * The versioned models that a text names. `words` are the variant names already in use. A new one
 * counts if it is capitalised, but not after the version in a `headline`, where every word can be.
 */
export function namesIn(text, words = new Set(), headline = false) {
  const found = new Map();
  // An ID can write 5.7 as 5-7.
  const dotted = text.replace(/(?<=[a-z]-)(\d)-(\d)(?=$|-[a-z]|[^\w.-])/g, "$1.$2");
  for (const [all, brand, middle, gap, letter, version, next] of dotted.matchAll(pattern)) {
    // An ID ends at a space: "qwen4-max non-thinking".
    const rest = next.startsWith("-") ? next.split(" ")[0] : next;
    const slug = all + rest === (all + rest).toLowerCase();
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
    const capital = (word) => word[0].toUpperCase() + word.slice(1);
    const { lab, name } = brands.get(brand.toLowerCase());
    const model = { lab, brand: name, gap, letter: letter.toUpperCase(), version: Number(version) };
    const full = { ...model, digits: version, before: before.map(capital), after: after.map(capital) };
    found.set(parts(written(full)).sort().join(" "), full);
  }
  return [...found.values()];
}

const written = ({ brand, gap, letter, digits, before, after }) =>
  [[brand, ...before].join(" ") + gap + letter + digits, ...after].join(" ");

/**
 * The name in the lab's own style, going by its newest model: "gpt-6.3-sol" is "GPT-6.3 Sol". The
 * app needs the exact name to notice the release.
 */
export function styled(model, released) {
  const examples = released
    .filter((item) => item.lab === model.lab)
    .sort((a, b) => b.released.localeCompare(a.released))
    .flatMap((item) => namesIn(item.name))
    .filter((item) => item.brand === model.brand);
  const example = examples[0];
  if (!example) return written({ ...model, gap: model.gap || " " });
  const { gap, letter } = example;
  // "Claude 5.7 Sonnet" is "Claude Sonnet 5.7".
  const [first, ...others] = model.after;
  const leads = !model.before.length && examples.find((item) => [...item.before, ...item.after].includes(first))?.before.includes(first);
  const [before, after] = leads ? [[first], others] : [model.before, model.after];
  return written({ ...model, gap: before.length ? " " : gap, letter, before, after });
}
