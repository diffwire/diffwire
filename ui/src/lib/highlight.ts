import { createHighlighterCore } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";

const engine = createHighlighterCore({
  engine: createJavaScriptRegexEngine(),
  themes: [
    import("shiki/themes/github-dark.mjs"),
    import("shiki/themes/github-light.mjs"),
  ],
  langs: [],
});
const grammars = {
  javascript: () => import("shiki/langs/javascript.mjs"),
  typescript: () => import("shiki/langs/typescript.mjs"),
  python: () => import("shiki/langs/python.mjs"),
  shellscript: () => import("shiki/langs/shellscript.mjs"),
  rust: () => import("shiki/langs/rust.mjs"),
  json: () => import("shiki/langs/json.mjs"),
  powershell: () => import("shiki/langs/powershell.mjs"),
  yaml: () => import("shiki/langs/yaml.mjs"),
};
const aliases = new Map(
  Object.entries({
    js: "javascript",
    ts: "typescript",
    py: "python",
    sh: "shellscript",
    shell: "shellscript",
    bash: "shellscript",
    rs: "rust",
    yml: "yaml",
  }),
);
export async function highlight(code: string, language: string) {
  const highlighter = await engine;
  const lang = aliases.get(language) ?? language;
  const supported = Object.hasOwn(grammars, lang);
  if (supported)
    await highlighter.loadLanguage(grammars[lang as keyof typeof grammars]());
  return highlighter.codeToHtml(code, {
    lang: supported ? lang : "text",
    themes: { dark: "github-dark", light: "github-light" },
    defaultColor: false,
  });
}
