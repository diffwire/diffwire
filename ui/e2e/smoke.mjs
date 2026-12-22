import { remote, Key } from "webdriverio";
import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fixture } from "./fixture.mjs";
import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";

async function withApp(localAppData, run) {
  const driver = spawn(
    "tauri-driver",
    ["--native-driver", resolve("../tools/msedgedriver.exe")],
    {
      stdio: "inherit",
      windowsHide: true,
      env: { ...process.env, LOCALAPPDATA: localAppData },
    },
  );
  let browser;
  try {
    for (let count = 0; count < 60; count++) {
      try {
        if ((await fetch("http://127.0.0.1:4444/status")).ok) break;
      } catch {}
      await delay(100);
    }
    browser = await remote({
      hostname: "127.0.0.1",
      port: 4444,
      path: "/",
      logLevel: "error",
      connectionRetryCount: 0,
      connectionRetryTimeout: 20000,
      capabilities: {
        "wdio:enforceWebDriverClassic": true,
        "tauri:options": {
          application: resolve("../target/debug/diffwire.exe"),
        },
      },
    });
    await run(browser);
  } catch (error) {
    if (browser)
      console.error(await browser.execute(() => document.body.innerText));
    throw error;
  } finally {
    try {
      await browser?.deleteSession();
    } finally {
      driver.kill();
    }
  }
}

// 1. Fresh profile opens on the first-run picker and passes via Skip.
const freshLocalAppData = mkdtempSync(resolve("../target/smoke-fresh-"));
await withApp(freshLocalAppData, async (browser) => {
  const get = (selector) => browser.$(selector);
  const wait = (selector) => get(selector).waitForDisplayed({ timeout: 10000 });
  await wait('[data-testid="onboarding-picker"]');
  assert.match(
    await get('[data-testid="onboarding-picker"] h1').getText(),
    /Choose what to follow/,
  );
  await get("button=Skip").click();
  await wait('nav [aria-label^="Claude Code"]');
  console.log("Windows fresh-profile onboarding smoke passed");
});

// 2. Existing fixture profile skips onboarding and runs cache + refresh smoke.
const path = fixture();
await withApp(dirname(dirname(path)), async (browser) => {
  const get = (selector) => browser.$(selector);
  const wait = (selector) => get(selector).waitForDisplayed({ timeout: 10000 });
  await wait("#row-atlas0");
  await get('nav [aria-label^="Atlas Studio"]').click();
  await wait("article [aria-label='Mark as read']");
  await get("article [aria-label='Mark as read']").click();
  await wait("article [aria-label='Mark as unread']");
  await get(".search input").setValue("search");
  await browser.waitUntil(async () => (await browser.$$(".item").length) === 3);
  assert.equal(await get("section strong").getText(), "Atlas Studio");
  await browser.keys([Key.Ctrl, "k"]);
  await wait('[role="combobox"]');
  await browser.keys(Key.ArrowDown);
  await browser.waitUntil(
    async () =>
      (await get('[role="combobox"]').getAttribute("aria-activedescendant")) ===
      "command-1",
  );
  await wait('[role="option"][aria-selected="true"]');
  assert.equal(
    (await get('[role="option"][aria-selected="true"]').getText()).split(
      "\n",
    )[0],
    "Refresh Atlas Studio",
  );
  await browser.keys(Key.Enter);
  await wait(".notice");
  assert.match(await get(".notice").getText(), /Showing saved notes/);
  await wait("#row-atlas0");
  await get('nav [aria-label^="Atlas Studio"]').click({ button: "right" });
  await wait('[role="menu"]');
  await get("div=Mark all as read").click();
  await wait('[role="dialog"]');
  assert.match(
    await get('[role="dialog"]').getText(),
    /Mark 2 releases in Atlas Studio/,
  );
  await get("button=Cancel").click();
  console.log("Windows cache and refresh smoke passed");
});
