const FILE_EXTENSIONS = new Set([
  "avif",
  "bat",
  "cfg",
  "cjs",
  "cpp",
  "cs",
  "css",
  "csv",
  "dmg",
  "env",
  "exe",
  "gif",
  "gz",
  "htm",
  "html",
  "ini",
  "java",
  "jpeg",
  "jpg",
  "js",
  "json",
  "jsx",
  "lock",
  "log",
  "md",
  "mjs",
  "pdf",
  "png",
  "ps1",
  "py",
  "rb",
  "sql",
  "svelte",
  "svg",
  "tar",
  "toml",
  "ts",
  "tsx",
  "txt",
  "vue",
  "webp",
  "xml",
  "yaml",
  "yml",
  "zip",
]);

// Letters and dots that can pass for the Latin ones in an address, with the mathematical ones. Other scripts are left out:
// they don't look alike, and some are written without spaces, as in `Node.jsのリリース`.
const LETTER = String.raw`\p{Script=Latin}\p{Script=Cyrillic}\p{Script=Greek}\p{Script=Armenian}\p{Script=Cherokee}\u{1d400}-\u{1d7ff}\u210a-\u2113\u2115\u2119-\u211d\u2124\u2128\u212c-\u2139`;
const LABEL = String.raw`[${LETTER}\p{N}](?:[${LETTER}\p{M}\p{N}-]*[${LETTER}\p{M}\p{N}])?`;
const BARE_DOMAIN_RE = new RegExp(
  String.raw`^(${LABEL}(?:[.․．]${LABEL})+)([:/?#].*)?$`,
  "u",
);

function normalizeDomain(host: string): string {
  return host.trim().toLowerCase().replace(/\.$/, "").replace(/^www\./, "");
}

/**
 * If `text` looks like a URL or domain name, returns its normalized hostname;
 * otherwise returns `null`. Avoids false positives on plain version strings
 * (`v1.2.3`) and common filenames (`CHANGELOG.md`, `package.json`).
 */
export function extractTextDomain(raw: string): string | null {
  const text = raw.replace(/\p{Default_Ignorable_Code_Point}/gu, "").trim().replace(/^[<("'`]+|[>)"'`.,;:!?]+$/g, "");
  if (!text || /\s/.test(text)) return null;

  if (/^(?:https?:)?\/\//i.test(text)) {
    try {
      const parsed = new URL(text.startsWith("//") ? "https:" + text : text);
      return parsed.hostname ? normalizeDomain(parsed.hostname) : null;
    } catch {
      return null;
    }
  }

  const match = BARE_DOMAIN_RE.exec(text);
  if (!match) return null;
  // Writes variants such as `ⅰ` and `．` as the usual characters.
  const host = match[1].normalize("NFKC");
  if (!/[a-z]/i.test(host)) return null;
  const rest = match[2] ?? "";
  const labels = host.split(".");
  const tld = labels[labels.length - 1].toLowerCase();
  if (!/^[\p{L}\p{M}]{2,}$/u.test(tld)) return null;
  if (!rest && labels.length === 2 && FILE_EXTENSIONS.has(tld)) return null;
  try {
    // Writes other alphabets as `xn--`, the way link addresses have them.
    return normalizeDomain(new URL(`https://${host}`).hostname);
  } catch {
    return normalizeDomain(host);
  }
}

export type LinkCheckResult =
  | { confirm: false; domain: string }
  | {
      confirm: true;
      domain: string;
      reason: "custom" | "mismatch";
      shownDomain: string | null;
    };

export function checkNoteLink(
  href: string,
  linkText: string,
  sourceOfficial: boolean,
): LinkCheckResult {
  let domain = "";
  try {
    domain = new URL(href).hostname;
  } catch {
    return { confirm: true, domain: href, reason: "custom", shownDomain: null };
  }
  const normalizedDest = normalizeDomain(domain);
  const shownDomain = extractTextDomain(linkText);
  if (shownDomain && shownDomain !== normalizedDest) {
    return {
      confirm: true,
      domain,
      reason: "mismatch",
      shownDomain,
    };
  }
  if (!sourceOfficial) {
    return {
      confirm: true,
      domain,
      reason: "custom",
      shownDomain: null,
    };
  }
  return { confirm: false, domain };
}
