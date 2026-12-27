# Model tracker

The **Models** page lists released and rumoured AI models. It is off until someone turns it on, and downloads two lists while it is on (Decision 33 in [the spec](tech-stack.md)):

- **Released models** come from [models.dev](https://models.dev), a community list. Diffwire shows the last 12 months from the labs in [`labs.toml`](../crates/core/assets/labs.toml).
- **Rumours** come from [`rumours.json`](https://github.com/diffwire/diffwire/blob/ci/rumours/rumours.json) on this repository's `ci/rumours` branch. A change there reaches everyone at their next check, without an app update.

## How the rumours stay up to date

[A workflow](../.github/workflows/rumours.yml) runs [`scripts/rumours/update.mjs`](../scripts/rumours/update.mjs) every six hours and commits the result to the `ci/rumours` branch. Nobody approves the changes. It needs no key, and reads:

| Source | Evidence |
| --- | --- |
| The labs' news feeds, and posts on X by people who speak for a lab, when a TestingCatalog article embeds them | `official`, if a sentence says that the model is coming |
| Code that the labs publish, without tests, examples and comments | `sighting` |
| TestingCatalog, LobeBase and pull requests to the main tools that run open models | `claim` |

- **A new name** gets an entry with fixed wording and a link. It must have a version number at or above the lab's newest (an announcement may name an older one), and must not be on models.dev, OpenRouter or the lab's Hugging Face page. If one of the last two can't be read, nothing is added.
- **A listed rumour** gets better evidence when there is some, with a new summary, and any later word from the lab. More claims add nothing.
- **A rumour nobody mentions** is dropped after 60 days if it is Weak or Likely and after 180 days otherwise, unless its stated date is still ahead. It returns if someone names it again.
- **More than 10 new names at once** stop the run without a change, because a page is probably being misread. So does a broken list. GitHub then emails whoever last edited the workflow's schedule.

It can't read X itself, and it only knows the model families in [`names.mjs`](../scripts/rumours/names.mjs). A family with a new name needs a word there.

## Editing the rumours by hand

This is never needed, but `rumours.json` can be edited on the `ci/rumours` branch. The workflow keeps the wording of an entry until it finds better evidence. **Delete an entry and it stays deleted**: `state.json` remembers every name that was listed. Remove the name there too to allow it again.

Each rumour has an `id`, a `lab` (an id from `labs.toml`), the `name` the lab is expected to use, a one or two sentence `summary`, and:

- `evidence`: at least one item, with who said or found it, what it shows in your own words or a short quote, its date and an HTTPS link you have opened. The date is the day the linked page was published.
- `expected`: what someone said about the date, and who. Set `by` to the last day that fits, but only if they named one: the app calls the rumour overdue after it. Use `null` if nobody gave a date.
- `checked`: the last day the workflow ran, or you looked for news. After 14 days the app says it may be out of date.

### The rating

Nobody picks a rating. It follows from the best evidence:

| Rating | Evidence |
| --- | --- |
| Confirmed | `official`: the lab, or someone who speaks for it, says in public that it is coming |
| Strong | `sighting`: the name was seen in the lab's own product, documentation or code |
| Likely | Two `report`s: publications with sources of their own |
| Weak | One `report`, or any number of `claim`s |

A `denial` is shown but does not change the rating.

- **Count each origin once.** Ten sites repeating one leak are one item: link the first, or the clearest.
- An executive's word makes the model Confirmed. It says nothing about whether their date will hold.
- A name in someone's personal code is a `claim`, even if they work at the lab.

### When a rumour ends

**Keep the entry when the model ships.** Leave its `id`, original `name`, evidence, summary and stated timing in place. If it shipped under another name, add `"released_as": "The published name"`. Otherwise leave that field out. Remove the entry if the rumour was wrong.

The tracker looks for the same lab and either name in the full models.dev list. It tries `released_as` first. Capitals and punctuation don't matter, but "Gemini 4 Neon" and "Gemini 4 Neon 2" are different models.

A match takes the rumour off the active list. The release keeps a story for each matching rumour, with the number of days from its earliest evidence to release if the evidence came first. After 12 months the release leaves the page and the rumour stays settled.

## Release history by lab

The last release is the latest dated entry up to today, even if it was more than a year ago. The tracker counts each release day once per lab. It uses the full saved list, including retired models. The reader takes the first date for copies with the same name and skips moving aliases with a separate “latest” word in the name or ID. Previews and variants released on separate days can still count separately. The tracker doesn't guess which names share a product line or version.

The gap range needs at least nine distinct days in the past 24 months and four in the past 12 months, including both cutoffs and today (UTC). Sort the gaps between consecutive days in the 24-month window. For `n` gaps, interpolate at zero-based positions `(n - 1) / 4` and `3 * (n - 1) / 4`. Round the lower end down and the upper end up to whole days. This describes the middle half of past gaps. It gives no date for a future model.

## Changes and watches

Each list's first successful download sets a silent baseline. Turning tracking off keeps the lists, watches and history. Turning it back on starts a fresh silent baseline for each list, so news from the gap doesn't arrive all at once. A failed request leaves the previous list intact.

The log keeps up to 200 changes for at most 90 days. It records new rumours, changes of rating or attributed timing, new denial links and releases dated today or up to 30 days ago. Use a stable rumour ID across edits. Rewording a summary or evidence, changing `checked`, reordering items, dropping a rumour, retiring a model or correcting its release date makes no entry.

A release gets one entry even if several rumours settle together. A late name match can link an existing entry without making it new again. The database remembers the lab and normalised name of reported or removed releases after the log expires, so a returning model stays quiet.

A watch can follow a lab or one model. A model watch follows the published name when a rumour settles. Each change starts unseen. Marking changes seen stops at the newest change ID the window had received.

Windows notifications are off by default. With `model_notifications` on, the app shows at most one notification for each check, and none while the Models page is open in the focused window. Clicking it while it is on screen opens Models; Windows does not report later clicks from its notification centre. For each check the app claims one group of unseen changes from the latest refresh for models or labs watched at both refresh and claim time. A claim survives restart and leaves the seen state alone. A later refresh replaces any unclaimed group.
