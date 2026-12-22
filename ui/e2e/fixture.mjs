import { DatabaseSync } from "node:sqlite";
import { readFileSync, readdirSync, mkdtempSync, mkdirSync } from "node:fs";
import { resolve, join } from "node:path";

// The app keeps its database in %LOCALAPPDATA%\<identifier>.
const { identifier } = JSON.parse(
  readFileSync("../crates/app/tauri.conf.json", "utf8"),
);

export function fixture() {
  const folder = mkdtempSync(resolve("../target/smoke-"));
  mkdirSync(join(folder, identifier));
  const path = join(folder, identifier, "notes.db");
  const db = new DatabaseSync(path);
  const scripts = "../crates/storage/migrations";
  const migrations = readdirSync(scripts)
    .filter((file) => file.endsWith(".sql"))
    .sort();
  for (const file of migrations)
    db.exec(readFileSync(join(scripts, file), "utf8"));
  // Some steps are code with no file, so take the version from the last file's number.
  db.exec("PRAGMA user_version=" + parseInt(migrations.at(-1)));
  const checked = new Date(Date.now() - 120000).toISOString();
  // Keep the fixture independent of live endpoints during startup.
  const bundled = readFileSync("../crates/core/assets/sources.toml", "utf8");
  for (const match of bundled.matchAll(/\[\[sources\]\]\s+id = "([^"]+)"/g))
    db.prepare("INSERT INTO seeded_defaults VALUES ('source',?,?)").run(
      match[1],
      checked,
    );
  db.prepare(
    "INSERT INTO app_meta VALUES ('global_last_checked_at',?),('mark_read_mode','manual'),('onboarding_complete','true')",
  ).run(checked);
  for (const [id, name] of [
    ["atlas", "Atlas Studio"],
    ["orbit", "Orbit CLI"],
    ["nova", "Nova Assist"],
    ["relay", "Relay Agent"],
  ]) {
    const endpoint = "https://127.0.0.1:1/releases";
    db.prepare(
      "INSERT INTO sources (id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json) VALUES(?,?,?,1,?,?,'rss_atom','{}')",
    ).run(id, name, name, "https://example.org/", endpoint);
    db.prepare(
      "INSERT INTO source_sync_state (source_id,last_checked_at,last_success_at,last_status) VALUES (?,?,?,'ok')",
    ).run(id, checked, checked);
    const titles = [
      "Workspace search and pinned files",
      "Faster project indexing",
      "Search across branches",
      "Review changes in context",
      "Keyboard shortcuts for search",
      "A quieter terminal",
    ];
    for (const [index, title] of titles.entries()) {
      const date = new Date(Date.now() - 3600000 * (index + 1)).toISOString();
      const body =
        title +
        ". Open the command menu to jump to files and recent conversations.";
      db.prepare(
        "INSERT INTO releases (id,source_id,external_id,title,version,published_at,fetched_at,first_seen_at,url,body_markdown,body_plain,content_hash,official) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,1)",
      ).run(
        id + index,
        id,
        String(index),
        title,
        "v2.4." + (8 - index),
        date,
        date,
        date,
        "https://example.org/",
        body +
          "\n\n## What's new\n\n- Pin frequently used files to the workspace.\n- Filter by branch or file type.\n- Return to the last active tab with one keystroke.",
        body,
        String(index),
      );
    }
  }
  db.close();
  return path;
}
