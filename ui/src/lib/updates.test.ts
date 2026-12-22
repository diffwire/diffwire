import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { commands, events } from "./bindings";
import {
  AppUpdates,
  describe,
  noticeLabel,
  pending,
  type UpdateStatus,
} from "./updates.svelte";
import UpdateNotice from "./UpdateNotice.svelte";
import AppUpdatesView from "./AppUpdates.svelte";

const downloading = (percent: number | null): UpdateStatus => ({
  phase: "downloading",
  version: "0.2.0",
  notes: "Faster refresh",
  percent,
});
const ready: UpdateStatus = {
  phase: "ready",
  version: "0.2.0",
  notes: "Faster refresh",
};
const failed: UpdateStatus = {
  phase: "failed",
  version: "0.2.0",
  message: "The update failed signature verification and was discarded.",
};

let emit: (status: UpdateStatus) => void;
/** A fresh store per test, so no subscription or state leaks between tests. */
let store: AppUpdates;
beforeEach(() => {
  vi.spyOn(events.updateStatus, "listen").mockImplementation(
    async (callback) => {
      emit = (payload) => callback({ event: "update-status", id: 1, payload });
      return () => {};
    },
  );
  vi.spyOn(commands, "updateState").mockResolvedValue({
    current_version: "0.1.0",
    status: { phase: "idle" },
  });
  store = new AppUpdates();
  store.current = "0.1.0";
});
afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

/** The backend reports this status, both now and in the startup snapshot. */
function given(status: UpdateStatus) {
  store.status = status;
  vi.mocked(commands.updateState).mockResolvedValue({
    current_version: "0.1.0",
    status,
  });
}

function render(component: typeof UpdateNotice | typeof AppUpdatesView) {
  const view = mount(component, {
    target: document.body,
    props: { updates: store },
  });
  flushSync();
  return {
    text: () => document.body.textContent?.replace(/\s+/g, " ").trim() ?? "",
    button: (name: string) =>
      Array.from(document.querySelectorAll("button")).find((button) =>
        button.textContent?.includes(name),
      ),
    destroy: () => unmount(view),
  };
}

it("describes every update state", () => {
  expect(describe({ phase: "idle" })).toBe("");
  expect(describe({ phase: "checking" })).toBe("Checking for updates…");
  expect(describe({ phase: "up_to_date" })).toBe("Diffwire is up to date.");
  expect(describe(downloading(null))).toBe("Downloading version 0.2.0…");
  expect(describe(downloading(42))).toBe("Downloading version 0.2.0… 42%");
  expect(describe(ready)).toBe(
    "Version 0.2.0 is verified and ready to install.",
  );
  expect(describe(failed)).toBe(failed.message);
});

it("offers only downloading, ready and failed updates in the rail", () => {
  expect(pending({ phase: "idle" })).toBeNull();
  expect(pending({ phase: "checking" })).toBeNull();
  expect(pending({ phase: "up_to_date" })).toBeNull();
  const labels = [downloading(5), ready, failed].map((status) => {
    const update = pending(status);
    return update && noticeLabel(update);
  });
  expect(labels).toEqual([
    "Update available v0.2.0",
    "Restart to update",
    "Update failed",
  ]);
});

it("keeps an event that arrives before the startup snapshot", async () => {
  store = new AppUpdates();
  vi.mocked(commands.updateState).mockImplementation(async () => {
    emit(downloading(10));
    return { current_version: "0.1.0", status: { phase: "idle" } };
  });
  await store.start();
  await store.start();
  expect(store.current).toBe("0.1.0");
  expect(store.status).toEqual(downloading(10));
  expect(events.updateStatus.listen).toHaveBeenCalledTimes(1);
});

it("keeps an event that arrives before the check response", async () => {
  vi.spyOn(commands, "checkForUpdates").mockImplementation(async () => {
    emit(ready);
    return { status: "ok", data: downloading(0) };
  });
  await store.start();
  await store.check();
  expect(store.status).toEqual(ready);
  expect(store.checking).toBe(false);
});

it("clears a stale error once an event resolves the update", async () => {
  const stale = "Could not reach the update server.";
  const resolved: UpdateStatus[] = [
    { phase: "up_to_date" },
    downloading(0),
    ready,
  ];
  await store.start();
  for (const status of resolved) {
    store.error = stale;
    emit({ phase: "checking" });
    emit(failed);
    expect(store.error).toBe(stale);
    emit(status);
    expect(store.error).toBe("");
  }
});

it("puts off a ready update until its status changes", () => {
  store.status = downloading(50);
  store.later();
  expect(store.notice).toEqual(downloading(50));
  store.status = ready;
  store.later();
  expect(store.notice).toBeNull();
  store.status = failed;
  expect(store.notice).toEqual(failed);
});

it("renders nothing in the rail while idle", () => {
  const view = render(UpdateNotice);
  expect(view.text()).toBe("");
  view.destroy();
});

it("shows download progress in the rail", async () => {
  const view = render(UpdateNotice);
  await store.start();
  emit(downloading(42));
  flushSync();
  const button = view.button("Update available");
  expect(view.text()).toBe("Update available v0.2.0 42%");
  expect(button?.getAttribute("aria-label")).toBe(
    "Update available v0.2.0, 42% downloaded",
  );
  view.destroy();
});

it("opens version details with Later while downloading", async () => {
  given(downloading(42));
  const view = render(UpdateNotice);
  view.button("Update available")?.click();
  await tick();
  flushSync();
  expect(view.text()).toContain("Diffwire 0.2.0");
  expect(view.text()).toContain("You have version 0.1.0");
  expect(view.text()).toContain("Faster refresh");
  expect(view.text()).toContain("Downloading version 0.2.0… 42%");
  expect(document.querySelector("progress")?.value).toBe(42);
  expect(view.button("Restart to update")).toBeUndefined();
  view.button("Later")?.click();
  flushSync();
  expect(view.button("Update available")).toBeDefined();
  view.destroy();
});

it("offers Restart to update only once the update is verified", async () => {
  const restart = vi
    .spyOn(commands, "restartToUpdate")
    .mockResolvedValue({ status: "ok", data: null });
  given(ready);
  const view = render(UpdateNotice);
  view.button("Restart to update")?.click();
  await tick();
  flushSync();
  expect(view.text()).toContain("verified and ready to install");
  const buttons = Array.from(document.querySelectorAll("[role=dialog] button"));
  expect(buttons.map((button) => button.textContent?.trim())).toEqual([
    "Later",
    "Restart to update",
  ]);
  (buttons[1] as HTMLButtonElement).click();
  expect(restart).toHaveBeenCalledOnce();
  view.destroy();
});

it("explains a failed download and retries", async () => {
  const check = vi
    .spyOn(commands, "checkForUpdates")
    .mockResolvedValue({ status: "ok", data: downloading(0) });
  given(failed);
  const view = render(UpdateNotice);
  view.button("Update failed")?.click();
  await tick();
  flushSync();
  expect(document.querySelector("[role=alert]")?.textContent).toBe(
    failed.message,
  );
  view.button("Retry")?.click();
  await vi.waitFor(() => expect(store.status).toEqual(downloading(0)));
  expect(check).toHaveBeenCalledOnce();
  view.destroy();
});

it("shows the version and a manual up-to-date result in Settings", async () => {
  const check = vi
    .spyOn(commands, "checkForUpdates")
    .mockResolvedValue({ status: "ok", data: { phase: "up_to_date" } });
  const view = render(AppUpdatesView);
  expect(view.text()).toBe("Diffwire 0.1.0 (beta) Check for updates");
  view.button("Check for updates")?.click();
  flushSync();
  expect(view.button("Checking…")?.disabled).toBe(true);
  await vi.waitFor(() =>
    expect(view.text()).toBe(
      "Diffwire 0.1.0 (beta) Diffwire is up to date. Check for updates",
    ),
  );
  expect(check).toHaveBeenCalledOnce();
  view.destroy();
});

it("reports manual check errors in Settings", async () => {
  vi.spyOn(commands, "checkForUpdates").mockResolvedValue({
    status: "error",
    error: {
      message:
        "Could not reach the update server. Check your connection and try again.",
      field: null,
    },
  });
  const view = render(AppUpdatesView);
  view.button("Check for updates")?.click();
  await vi.waitFor(() =>
    expect(document.querySelector("[role=alert]")?.textContent).toBe(
      "Could not reach the update server. Check your connection and try again.",
    ),
  );
  expect(view.button("Check for updates")?.disabled).toBe(false);
  view.destroy();
});

it("offers Restart to update in Settings and reports a failed start", async () => {
  const restart = vi.spyOn(commands, "restartToUpdate").mockResolvedValue({
    status: "error",
    error: {
      message: "The update is not ready yet. Please check for updates again.",
      field: null,
    },
  });
  given(ready);
  const view = render(AppUpdatesView);
  expect(view.text()).toBe(
    "Diffwire 0.1.0 (beta) Version 0.2.0 is verified and ready to install. Restart to update",
  );
  const button = view.button("Restart to update");
  button?.click();
  flushSync();
  expect(button?.disabled).toBe(true);
  button?.click();
  await vi.waitFor(() =>
    expect(document.querySelector("[role=alert]")?.textContent).toBe(
      "The update is not ready yet. Please check for updates again.",
    ),
  );
  expect(button?.disabled).toBe(false);
  expect(restart).toHaveBeenCalledOnce();
  view.destroy();
});
