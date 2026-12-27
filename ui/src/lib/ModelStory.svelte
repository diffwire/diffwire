<script lang="ts">
  import ArrowRight from "@lucide/svelte/icons/arrow-right";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import { library as lib } from "./state.svelte";
  import { expected, meter, review, tags, tile } from "./ModelParts.svelte";
  import ModelRow from "./ModelRow.svelte";
  import ModelWatch from "./ModelWatch.svelte";
  import {
    identity,
    longDay,
    plural,
    ratings,
    rhythm,
    storyEvents,
    website,
    type Model,
    type OpenStory,
  } from "./models";

  let { model, open, showLab }: {
    model: Model; open: OpenStory; showLab: (lab: string) => void;
  } = $props();

  let lab = $derived(lib.labNames.get(model.lab) ?? model.lab);
  let released = $derived("released" in model ? model : undefined);
  let rumour = $derived("rating" in model ? model : undefined);
  let stories = $derived(released?.stories ?? []);
  let lead = $derived(Math.max(0, ...stories.map((story) => story.days_to_release ?? 0)));
  let events = $derived.by(() => {
    // Two rumours about one model can share a link.
    const evidence = new Map(
      (rumour ? [rumour] : stories).flatMap((item) => item.evidence.map((e) => [e.url, e] as const)),
    );
    const changes = lib.tracker?.changes.filter((change) => identity(change) === identity(model)) ?? [];
    return storyEvents(
      [...evidence.values()],
      changes,
      released && {
        date: released.released,
        title: "Released",
        text: `${lab} released ${model.name}.`,
        url: "https://models.dev",
      },
    );
  });
  let related = $derived.by(() => {
    const others = <T extends Model>(items: T[] = []) =>
      items.filter((item) => item.lab === model.lab && item.key !== model.key);
    return [...others(lib.tracker?.rumours).slice(0, 2), ...others(lib.tracker?.released)].slice(0, 4);
  });
</script>

<div class="story">
  <div class="model-head">
    {@render tile(model.lab, true)}
    <div class="headline">
      <h1>{model.name}</h1>
      <div class="meta">
        {lab} · {released ? "Released " + longDay(released.released) : "Rumoured"}
        {@render tags(model)}
      </div>
    </div>
    <ModelWatch {model} lab={model.lab} />
  </div>

  {#if rumour}
    <p class="summary">{rumour.summary}</p>
    <div class="facts">
      <div>
        <span class="rating" data-rating={rumour.rating}>{@render meter(rumour.rating)}</span>
        <span class="muted">{ratings[rumour.rating].meaning}.</span>
      </div>
      {@render expected(rumour)}
    </div>
  {:else if stories.length}
    {#if lead}<p class="summary">First reported {plural(lead, "day")} before release.</p>{/if}
    <div class="facts">
      {#each stories as story (story.id)}
        {#if story.name !== model.name}
          <p class="muted">Rumoured as “{story.name}”</p>
        {/if}
        {#if story.rating}
          <div>
            <span>Before release</span>
            <span class="rating" data-rating={story.rating}>{@render meter(story.rating)}</span>
            <span class="muted">{ratings[story.rating].meaning}.</span>
          </div>
        {/if}
        {#if story.expected}{@render expected(story)}{/if}
      {/each}
    </div>
  {/if}

  <div class="story-head">
    <h2>{rumour ? "Evidence" : stories.length ? "From rumour to release" : "Release details"}</h2>
    {#if rumour}{@render review(rumour)}{/if}
  </div>
  <ol class="story-log">
    {#each events as event}
      <li>
        <time datetime={event.date}>{longDay(event.date)}</time>
        <span class="track" aria-hidden="true"></span>
        <div>
          <div class="event-head">
            <strong class:notice-text={event.title === "Denied"}>{event.title}</strong>
            {#if event.url}
              <a href={event.url} title={event.url}>{website(event.url)}<ExternalLink size={13} /></a>
            {/if}
          </div>
          <p>{#if event.who}<strong>{event.who}</strong>{" · "}{/if}{event.text}</p>
        </div>
      </li>
    {/each}
  </ol>

  <div class="more-lab">
    <div class="story-head">
      <h2>More from {lab}</h2>
      <ModelWatch lab={model.lab} />
    </div>
    <p class="muted">{rhythm(lib.tracker?.rhythms[model.lab], lib.today)}</p>
    {#if related.length}
      <ul class="released">
        {#each related as item (identity(item))}<ModelRow model={item} {open} related />{/each}
      </ul>
    {/if}
    <button class="model-action" onclick={() => showLab(model.lab)}>
      All {lab} models <ArrowRight size={14} />
    </button>
  </div>
</div>
