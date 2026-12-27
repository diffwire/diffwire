# Model tracker

The **Models** page lists released and rumoured AI models. It is off until someone turns it on, and downloads two lists while it is on (Decision 33 in [the spec](tech-stack.md)):

- **Released models** come from [models.dev](https://models.dev), a community list. Diffwire shows the last 12 months from the labs in [`labs.toml`](../crates/core/assets/labs.toml).
- **Rumours** come from [`data/rumours.json`](../data/rumours.json) on this repository's `main` branch. A merged change reaches everyone at their next check, without an app update.

## Editing the rumours

Change `data/rumours.json` in a pull request. `cargo test -p diffwire-core tracker` checks it.

Each rumour has an `id`, a `lab` (an id from `labs.toml`), the `name` the lab is expected to use, a one or two sentence `summary`, and:

- `evidence`: at least one item, with who said or found it, what it shows in your own words or a short quote, its date and an HTTPS link you have opened. The date is the day the linked page was published.
- `expected`: what someone said about the date, and who. Set `by` to the last day that fits, but only if they named one: the app calls the rumour overdue after it. Use `null` if nobody gave a date.
- `checked`: the day you last looked for news. After 14 days the app says it may be out of date.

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

It disappears by itself once models.dev lists a model with the same name from the same lab. Capitals and punctuation don't matter, but "Gemini 4 Neon" is not "Gemini 4 Neon 2". Remove the entry afterwards. If the model came out under another name, or the rumour was wrong, remove it straight away.
