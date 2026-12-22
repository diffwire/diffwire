import type {
  PollInterval,
  ReleaseChannel,
  SourceHealthStatus,
  Source_Serialize as Source,
  WireTimestamp,
} from "./bindings";

export function statusLabel(status: SourceHealthStatus) {
  return status.replaceAll("_", " ");
}
export function trustLabel(source: Pick<Source, "official">) {
  return source.official ? "Official" : "Custom";
}
export function channelLabel(channel: ReleaseChannel): string | null {
  switch (channel) {
    case "stable":
      return null;
    case "nightly":
      return "Nightly";
    case "canary":
      return "Canary";
    case "alpha":
      return "Alpha";
    case "beta":
      return "Beta";
    case "rc":
      return "RC";
    case "preview":
      return "Preview";
    case "dev":
      return "Dev";
    case "prerelease":
      return "Pre-release";
  }
}
export function checkStatus(
  pending: number,
  total: number,
  checked: WireTimestamp | null,
  now: number,
) {
  if (pending > 0) {
    const current = Math.min(total, total - pending + 1);
    return `Checking ${current} of ${total}…`;
  }
  if (checked) {
    const ago = relative(checked, now);
    return `Checked ${ago}${ago === "just now" ? "" : " ago"}`;
  }
  return "Never checked";
}
export function feedCount(total: number, unread: number) {
  return `${total} ${total === 1 ? "release" : "releases"} · ${unread} unread`;
}
export function nextCheckLabel(
  nextCheck: WireTimestamp | null,
  pollInterval: PollInterval | undefined,
  now: number,
): string | null {
  if (!pollInterval || pollInterval === "off" || !nextCheck) return null;
  const remainingMs = Date.parse(nextCheck) - now;
  if (Number.isNaN(remainingMs)) return null;
  const minutes = Math.max(1, Math.ceil(remainingMs / 60000));
  return `Next check in ${minutes} min`;
}
export function problemCountLabel(count: number): string | null {
  if (count <= 0) return null;
  return count === 1
    ? "1 source has a problem"
    : `${count} sources have problems`;
}

export function relative(date: WireTimestamp, now: number) {
  const seconds = Math.max(0, (now - Date.parse(date)) / 1000);
  for (const [unit, size] of [
    ["yr", 31536000],
    ["mo", 2592000],
    ["d", 86400],
    ["hr", 3600],
    ["min", 60],
  ] as const) {
    if (seconds >= size) return Math.floor(seconds / size) + " " + unit;
  }
  return "just now";
}
const formatter = new Intl.DateTimeFormat(undefined, {
  day: "numeric",
  month: "long",
  year: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});
const shortDate = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  year: "numeric",
  timeZone: "UTC",
});
export function exact(date?: WireTimestamp | null) {
  return date ? formatter.format(new Date(date)) : "Never";
}
export function publicationDate(row: {
  published_at: WireTimestamp;
  published_at_estimated: boolean;
}) {
  return row.published_at_estimated
    ? "Date unknown"
    : shortDate.format(new Date(row.published_at));
}
export function versionLabel(row: {
  version: string | null;
  published_at: WireTimestamp;
  published_at_estimated: boolean;
}) {
  return row.version?.trim() || publicationDate(row);
}
export function publication(
  row: {
    published_at_estimated: boolean;
    published_at: WireTimestamp;
    published_time_known: boolean;
    first_seen_at: WireTimestamp;
  },
  now?: number,
) {
  if (row.published_at_estimated)
    return now === undefined
      ? "Date unknown · First seen " + exact(row.first_seen_at)
      : "First seen " + relative(row.first_seen_at, now);
  if (!row.published_time_known) return publicationDate(row);
  return now === undefined
    ? exact(row.published_at)
    : relative(row.published_at, now);
}
// Enter and Space stay with the focused control's native activation behavior.
export function shortcut(key: string) {
  switch (key) {
    case "j":
    case "ArrowDown":
      return "next";
    case "k":
    case "ArrowUp":
      return "previous";
    case "m":
      return "toggle";
    case "o":
      return "open";
  }
}

export function navigation(key: string, index: number, length: number) {
  if (!length) return -1;
  const action = shortcut(key);
  if (action === "next") return Math.min(length - 1, index + 1);
  if (action === "previous") return Math.max(0, index - 1);
  return index;
}
