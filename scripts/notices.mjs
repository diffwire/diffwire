// Writes the licences of everything shipped inside Diffwire to the file the installer includes.
//
//   node scripts/notices.mjs          write it
//   node scripts/notices.mjs --check  fail if it is out of date
//
// Needs `npm ci` in ui/ and the crates of a finished Cargo build.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const output = join(root, "crates/app/THIRD-PARTY-NOTICES.txt");
const target = "x86_64-pc-windows-msvc";

const read = (path) => readFileSync(path, "utf8").replaceAll("\r\n", "\n").trim();
const own = (name) => read(join(root, "scripts/licences", name));
const mit = (holder) => `Copyright (c) ${holder}\n\n${own("mit.txt")}`;

/** Packages published without their licence file: who holds the copyright, or whose file has the same text. */
const holders = {
  "webview2-com": "2021 Bill Avery",
  "webview2-com-macros": "2021 Bill Avery",
  "webview2-com-sys": "2021 Bill Avery",
  "marked-shiki": "Beni Arisandi",
};
const sameText = {
  "alloc-stdlib": "alloc-no-stdlib",
  rusqlite_migration: "sync_wrapper",
  selectors: "cssparser",
};
/** npm lists these as build tools, but their CSS is in the app. */
const bundledTools = ["tailwindcss"];
/** The font packages' files leave out part of the fonts' own copyright line. */
const fonts = {
  "@fontsource-variable/inter": "inter.txt",
  "@fontsource-variable/jetbrains-mono": "jetbrains-mono.txt",
};

const isLicence = (file) => /^(licen[sc]e|copying|copyright|notice|unlicense)/i.test(file);

/** Licence files of a package, including those of the code it vendors. */
function licenceTexts(folder, nested) {
  const texts = [];
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) {
      if (nested && !/^(tests?|benches|examples)$/.test(entry.name)) texts.push(...licenceTexts(path, true));
    } else if (isLicence(entry.name) && !/\.(rs|py|go|html)$/.test(entry.name)) {
      texts.push(read(path));
    }
  }
  return texts;
}

function crates() {
  const args = ["metadata", "--locked", "--format-version", "1", "--filter-platform", target];
  const metadata = JSON.parse(
    execFileSync("cargo", args, { cwd: root, maxBuffer: 2 ** 28, stdio: ["ignore", "pipe", "inherit"] }),
  );
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const packages = new Map(metadata.packages.map((item) => [item.id, item]));
  const reached = new Set();
  const visit = (id) => {
    if (reached.has(id)) return;
    reached.add(id);
    for (const dependency of nodes.get(id).deps) {
      if (dependency.dep_kinds.some(({ kind }) => kind === null)) visit(dependency.pkg);
    }
  };
  visit(metadata.packages.find(({ name }) => name === "diffwire-app").id);
  return [...reached]
    .map((id) => packages.get(id))
    .filter(({ source }) => source)
    .map(({ name, version, license, authors, manifest_path }) => ({
      name,
      version,
      license,
      author: authors.map((author) => author.replace(/ <.*>/, "")).join(", "),
      url: `https://crates.io/crates/${name}/${version}`,
      texts: licenceTexts(dirname(manifest_path), true),
    }));
}

function npmPackages() {
  const lock = JSON.parse(read(join(root, "ui/package-lock.json"))).packages;
  const shipped = Object.entries(lock).filter(
    ([path, item]) => path && (!item.dev || bundledTools.includes(path.slice("node_modules/".length))),
  );
  return shipped.map(([path, { version }]) => {
    const folder = join(root, "ui", path);
    if (!existsSync(folder)) throw new Error(`${path} isn't installed: run npm ci in ui/`);
    const { name, license, author } = JSON.parse(read(join(folder, "package.json")));
    return {
      name,
      version,
      license,
      author: typeof author === "string" ? author.replace(/ [<(].*/, "") : author?.name,
      url: `https://www.npmjs.com/package/${name}/v/${version}`,
      texts: fonts[name] ? [read(join(root, "ui/public/licenses", fonts[name]))] : licenceTexts(folder, false),
    };
  });
}

/** Shiki's packages carry only its own licence, but the grammars and themes are other projects' work. */
function highlighting() {
  const { shiki, projects, files } = JSON.parse(own("highlighting.json"));
  const folder = join(root, "ui/node_modules/@shikijs");
  const used = new Set();
  const visit = (file) => {
    if (used.has(file)) return;
    used.add(file);
    const [kind, name] = file.split("/");
    // A grammar imports the ones it embeds.
    const code = read(join(folder, kind, "dist", `${name}.mjs`));
    for (const [, other] of code.matchAll(/^import .* from ["']\.\/([\w-]+)\.mjs["']/gm)) visit(`${kind}/${other}`);
  };
  const code = read(join(root, "ui/src/lib/highlight.ts"));
  for (const [, file] of code.matchAll(/["']shiki\/((?:langs|themes)\/[\w-]+)\.mjs["']/g)) visit(file);
  for (const kind of ["langs", "themes"]) {
    const { version } = JSON.parse(read(join(folder, kind, "package.json")));
    if (version !== shiki) {
      throw new Error(`@shikijs/${kind} is ${version}, but scripts/licences/highlighting.json was checked for ${shiki}`);
    }
  }
  const parts = new Map();
  for (const file of used) {
    if (!files[file]) throw new Error(`${file} is used for highlighting: add where it comes from to scripts/licences/highlighting.json`);
    for (const project of files[file]) parts.set(project, [...(parts.get(project) ?? []), file.split("/")[1]]);
  }
  return [...parts].map(([name, uses]) => {
    const { commit, license, text } = projects[name];
    return {
      name,
      version: `for highlighting ${uses.sort().join(", ")}`,
      license,
      url: `https://github.com/${name}/tree/${commit}`,
      texts: [own(join("highlighting", text))],
    };
  });
}

function withMissingTexts(packages) {
  for (const item of packages) {
    if (item.texts.length) continue;
    const donor = packages.find(({ name }) => name === sameText[item.name]);
    const holder = holders[item.name] ?? item.author;
    if (donor?.texts.length) item.texts = donor.texts;
    else if (item.license === "MIT" && holder) item.texts = [mit(holder)];
    else throw new Error(`${item.name} ${item.version} (${item.license}) has no licence file: add it to ${basename(import.meta.url)}`);
  }
  return packages;
}

function document(packages) {
  const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  packages.sort((a, b) => compare(a.name, b.name) || compare(a.version, b.version) || compare(a.url, b.url));
  // Most packages share a few texts, so each is printed once and referred to by number.
  const numbers = new Map();
  const number = (text) => {
    const key = text.replace(/\s+/g, " ");
    if (!numbers.has(key)) numbers.set(key, { id: numbers.size + 1, text });
    return numbers.get(key).id;
  };
  const list = packages.map(({ name, version, license, url, texts }) => {
    const ids = [...new Set(texts.map(number))].map((id) => `[${id}]`).join(" ");
    return `${name} ${version} (${license ?? "see text"}) ${ids}\n  ${url}`;
  });
  const rule = "=".repeat(78);
  return [
    "Diffwire is built with the third-party software listed here. The numbers after each",
    "entry are its licence texts, printed below the list. The link leads to its source code.",
    "Generated by scripts/notices.mjs.",
    "",
    ...list,
    ...[...numbers.values()].map(({ id, text }) => `\n${rule}\n[${id}]\n\n${text}`),
    "",
  ].join("\n");
}

const extras = [
  {
    name: "Microsoft Edge WebView2 loader",
    version: "SDK",
    license: "BSD-3-Clause",
    url: "https://www.nuget.org/packages/Microsoft.Web.WebView2",
    texts: [own("webview2-loader.txt")],
  },
  {
    name: "Rust standard library",
    version: "stable",
    license: "MIT OR Apache-2.0",
    url: "https://github.com/rust-lang/rust",
    texts: [mit("The Rust Project contributors")],
  },
];
const text = document([...withMissingTexts([...crates(), ...npmPackages()]), ...highlighting(), ...extras]);

if (!process.argv.includes("--check")) {
  writeFileSync(output, text);
} else if (!existsSync(output) || read(output) !== text.trim()) {
  console.error("Third-party notices are out of date: run node scripts/notices.mjs and commit the result.");
  process.exit(1);
}
