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

/** Sizes in powers of two are sold by their round name: 1048576 is 1M and 262144 is 256K. */
export function tokens(count: number | null) {
  if (!count) return null;
  const size = count % 32768 ? 1000 : 1024;
  if (count < size) return String(count);
  if (count < size * size) return Math.round(count / size) + "K";
  return Number((count / size / size).toFixed(2)) + "M";
}

const dollars = (amount: number) =>
  "$" +
  (Number.isInteger(amount)
    ? amount
    : amount.toLocaleString("en-US", {
        minimumFractionDigits: 2,
        maximumFractionDigits: 3,
      }));

/** Prices for a million tokens in and out. */
export function price(model: ReleasedModel) {
  const { input_price, output_price } = model;
  if (input_price === null || output_price === null) return null;
  if (!input_price && !output_price) return "Free";
  return `${dollars(input_price)} in · ${dollars(output_price)} out`;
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
