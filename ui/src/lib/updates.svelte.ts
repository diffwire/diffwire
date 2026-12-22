import {
  commands,
  events,
  type UpdateStatus_Serialize as UpdateStatus,
} from "./bindings";
import { errorMessage, request } from "./state.svelte";

export type { UpdateStatus };
export type PendingUpdate = Extract<UpdateStatus, { version: string }>;

/** The update the rail footer offers, if any. */
export function pending(status: UpdateStatus): PendingUpdate | null {
  return status.phase === "downloading" ||
    status.phase === "ready" ||
    status.phase === "failed"
    ? status
    : null;
}

/** Rail footer label. */
export function noticeLabel(update: PendingUpdate): string {
  switch (update.phase) {
    case "downloading":
      return "Update available v" + update.version;
    case "ready":
      return "Restart to update";
    case "failed":
      return "Update failed";
  }
}

/** One line describing the update state for Settings and the details popover. */
export function describe(status: UpdateStatus): string {
  switch (status.phase) {
    case "idle":
      return "";
    case "checking":
      return "Checking for updates…";
    case "up_to_date":
      return "Diffwire is up to date.";
    case "downloading":
      return (
        "Downloading version " +
        status.version +
        (status.percent === null ? "…" : "… " + status.percent + "%")
      );
    case "ready":
      return "Version " + status.version + " is verified and ready to install.";
    case "failed":
      return status.message;
  }
}

/** Event phases that supersede an earlier manual check or restart error. */
const RESOLVED = new Set<UpdateStatus["phase"]>([
  "up_to_date",
  "downloading",
  "ready",
]);

export class AppUpdates {
  current = $state("");
  status = $state.raw<UpdateStatus>({ phase: "idle" });
  /** Only manual checks and restarts report errors; background failures stay quiet. */
  error = $state("");
  checking = $state(false);
  /** Set while the installer starts; on Windows the app then exits. */
  restarting = $state(false);
  /** The update put off with Later stays hidden until its status changes. */
  dismissed = $state.raw<UpdateStatus>();
  notice = $derived(
    this.status === this.dismissed ? null : pending(this.status),
  );
  #started?: Promise<void>;
  /** Counts status events, so a slower command response never replaces a newer event. */
  #events = 0;

  start() {
    this.#started ??= this.#subscribe();
    return this.#started;
  }

  async #subscribe() {
    const seen = this.#events;
    await events.updateStatus.listen(({ payload }) => this.#receive(payload));
    const info = await commands.updateState();
    this.current = info.current_version;
    this.#settle(seen, info.status);
  }

  #receive(status: UpdateStatus) {
    this.#events++;
    this.status = status;
    if (RESOLVED.has(status.phase)) this.error = "";
  }

  /** Applies a command's status unless an event arrived since `seen`. */
  #settle(seen: number, status: UpdateStatus) {
    if (this.#events === seen) this.status = status;
  }

  async check() {
    this.checking = true;
    this.error = "";
    const seen = this.#events;
    try {
      this.#settle(seen, await request(commands.checkForUpdates()));
    } catch (error) {
      this.error = errorMessage(error, "Could not check for updates.");
    } finally {
      this.checking = false;
    }
  }

  async restart() {
    if (this.restarting) return;
    this.restarting = true;
    this.error = "";
    try {
      await request(commands.restartToUpdate());
    } catch (error) {
      this.error = errorMessage(error, "Could not start the update.");
      this.restarting = false;
    }
  }

  later() {
    if (this.status.phase !== "downloading") this.dismissed = this.status;
  }
}

export const updates = new AppUpdates();
