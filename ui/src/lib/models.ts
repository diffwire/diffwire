import type { ModelTracker_Serialize as ModelTracker, RumourRating } from "./bindings";

type RatedRumour = ModelTracker["rumours"][number];
type ReleasedModel = ModelTracker["released"][number];

/** How solid a rumour is, out of four. */
export const ratings: Record<
  RumourRating,
  { score: number; label: string; meaning: string }
> = {
  confirmed: {
    score: 4,
    label: "Confirmed",
    meaning: "The lab, or someone who speaks for it, says it is coming",
  },
  strong: {
    score: 3,
    label: "Strong",
    meaning: "The name was seen in the lab’s own product, documentation or code",
  },
  likely: {
    score: 2,
    label: "Likely",
    meaning: "Two or more independent reports",
  },
  weak: {
    score: 1,
    label: "Weak",
    meaning: "One report, or claims without proof",
  },
};

const day = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  timeZone: "UTC",
});
const month = new Intl.DateTimeFormat("en-GB", {
  month: "long",
  year: "numeric",
  timeZone: "UTC",
});
const fullDay = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  year: "numeric",
  timeZone: "UTC",
});
export const shortDay = (date: string) => day.format(new Date(date));
export const longDay = (date: string) => fullDay.format(new Date(date));

/** Released models by month, in the order they came. */
export function byMonth(models: ReleasedModel[]) {
  const months: { label: string; models: ReleasedModel[] }[] = [];
  for (const model of models) {
    const label = month.format(new Date(model.released));
    if (months.at(-1)?.label !== label) months.push({ label, models: [] });
    months.at(-1)!.models.push(model);
  }
  return months;
}

/** Labs from the bundled list plus any unknown lab IDs present in fetched items. */
export function allLabs(tracker: ModelTracker) {
  const known = new Set(tracker.labs.map((lab) => lab.id));
  const extra: { id: string; name: string }[] = [];
  for (const item of [...tracker.rumours, ...tracker.released]) {
    if (!known.has(item.lab)) {
      known.add(item.lab);
      extra.push({ id: item.lab, name: item.lab });
    }
  }
  return [...tracker.labs, ...extra];
}

/** Only the labs that have something to show. */
export function listedLabs(tracker: ModelTracker) {
  const used = new Set(
    [...tracker.rumours, ...tracker.released].map((item) => item.lab),
  );
  return allLabs(tracker).filter((lab) => used.has(lab.id));
}

export function olderTimestamp(left: string, right: string) {
  return Date.parse(left) <= Date.parse(right) ? left : right;
}

export function website(url: string) {
  return new URL(url).hostname.replace(/^www\./, "");
}

export type { RatedRumour, ReleasedModel };

export type Model = RatedRumour | ReleasedModel;
export type Change = ModelTracker["changes"][number];
export type Watch = ModelTracker["watches"][number];
export type OpenStory = (model: Model, origin: string) => void;
export type View = "all" | "released" | "rumoured" | "watching";

export const identity = ({ lab, key }: Watch) => JSON.stringify([lab, key]);

export function modelIndex(tracker?: ModelTracker) {
  const models = new Map<string, Model>();
  const rumours = new Map<string, Model>();
  for (const model of [...tracker?.rumours ?? [], ...tracker?.released ?? []]) {
    models.set(identity(model), model);
    if ("id" in model) rumours.set(model.id, model);
    else for (const story of model.stories) rumours.set(story.id, model);
  }
  const watches = new Set(tracker?.watches.map(identity));
  const unseen = tracker?.changes.filter((item) => !item.seen) ?? [];
  const dots = new Set(unseen.map(identity));
  const watched = (item: Watch) =>
    watches.has(identity(item)) || watches.has(identity({ lab: item.lab, key: null }));
  return { models, rumours, watches, unseen, dots, watched };
}

export function inView(index: ReturnType<typeof modelIndex>, view: View, lab: string) {
  return (item: Model | Change) => {
    if (lab && lab !== item.lab) return false;
    if (view === "watching") return index.watched(item);
    if (view === "all") return true;
    // Earlier changes follow their model when a rumour settles.
    const current = index.models.get(identity(item)) ?? item;
    const released = "released" in current || ("kind" in current && current.kind === "released");
    return released === (view === "released");
  };
}

export const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
const labels = {
  new_rumour: "new rumour",
  rating_changed: "rating change",
  timing_changed: "timing change",
  new_denial: "denial",
  released: "release",
};

export function tally(changes: Change[]) {
  return Object.entries(labels).flatMap(([kind, label]) => {
    const count = changes.filter((c) => c.kind === kind).length;
    return count ? [plural(count, label)] : [];
  }).join(" · ");
}

/** What was said about the date before and after. */
function timing({ from, to }: Extract<Change, { kind: "timing_changed" }>) {
  const say = (expected: RatedRumour["expected"]) => {
    if (!expected) return "no date given";
    const text = `“${expected.text}”`;
    // The same words from someone else, or with another deadline.
    return from?.text === to?.text
      ? `${text} according to ${expected.who}${expected.by ? ", by " + longDay(expected.by) : ""}`
      : text;
  };
  return `Now ${say(to)}, was ${say(from)}`;
}

export function detail(item: Change, model?: Model) {
  switch (item.kind) {
    case "new_rumour": return "New rumour";
    case "rating_changed": return `Rating changed from ${ratings[item.from].label} to ${ratings[item.to].label}`;
    case "timing_changed": return `Timing changed. ${timing(item)}`;
    case "new_denial": return `Denied by ${item.evidence.who} · ${item.evidence.text}`;
    case "released":
      return "Released" + (model && "released" in model ? " " + shortDay(model.released) : "");
  }
}

const dayMs = 86_400_000;
export const utcDay = (now: number) => Math.floor(now / dayMs);

export function rhythm(history: ModelTracker["rhythms"][string] | undefined, today: number) {
  if (!history) return "No releases listed in the last year.";
  const age = today - utcDay(Date.parse(history.last_release));
  const when = age === 0 ? "today" : age === 1 ? "yesterday" : plural(age, "day") + " ago";
  const last = `Last release ${when}.`;
  if (!history.gaps) return last;
  const { low, high } = history.gaps;
  return last + " Gaps are usually " + (low === high ? plural(low, "day") : `${low} to ${high} days`) + ".";
}

export function releaseDays(models: ReleasedModel[], today: number) {
  const days = Array.from({ length: 28 }, (_, i) => ({
    date: new Date((today - 27 + i) * dayMs).toISOString().slice(0, 10),
    releases: [] as ReleasedModel[],
  }));
  for (const model of models) {
    days[27 + utcDay(Date.parse(model.released)) - today]?.releases.push(model);
  }
  return days;
}

type StoryEvent = {
  date: string;
  title: string;
  text: string;
  who?: string;
  url?: string;
};

export function storyEvents(
  evidence: RatedRumour["evidence"],
  changes: Change[],
  release?: StoryEvent,
) {
  const titles = { sighting: "Name spotted", report: "Report", claim: "Claim", denial: "Denied" };
  let confirmed = false;
  const events: StoryEvent[] = [...evidence]
    .sort((a, b) => a.date.localeCompare(b.date))
    .map((item) => {
      const title = item.kind === "official"
        ? confirmed ? "Statement" : "First confirmation"
        : titles[item.kind];
      if (item.kind === "official") confirmed = true;
      return { ...item, title };
    });
  for (const change of [...changes].reverse()) {
    if (change.kind === "timing_changed")
      events.push({
        date: change.at.slice(0, 10),
        title: "Timing changed",
        text: timing(change) + ".",
      });
  }
  // Last, so that it comes after anything else from that day.
  if (release) events.push(release);
  return events.sort((a, b) => a.date.localeCompare(b.date));
}
