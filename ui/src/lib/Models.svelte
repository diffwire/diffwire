<script lang="ts">
  import Radar from "@lucide/svelte/icons/radar";
  import CalendarClock from "@lucide/svelte/icons/calendar-clock";
  import Check from "@lucide/svelte/icons/check";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { Select, Tooltip } from "bits-ui";
  import { library as lib } from "./state.svelte";
  import { productTiles } from "./tiles";
  import {
    allLabs,
    byMonth,
    listedLabs,
    longDay,
    ratings,
    shortDay,
    website,
  } from "./models";
  import type { ListCheck_Serialize as ListCheck } from "./bindings";

  let on = $derived(lib.prefs?.settings.track_models === "on");
  let tracker = $derived(lib.tracker);
  const views = { all: "All", rumoured: "Rumoured", released: "Released" };
  let view = $state<keyof typeof views>("all");
  /** An empty value would mean that nothing is chosen. */
  const everyLab = "*";
  let chosen = $state("");
  let knownLabs = $derived(tracker ? allLabs(tracker) : []);
  let labs = $derived(tracker ? listedLabs(tracker) : []);
  // The chosen lab may have left the list since.
  let lab = $derived(labs.some(({ id }) => id === chosen) ? chosen : "");
  let labOptions = $derived([
    { value: everyLab, label: "All labs" },
    ...labs.map(({ id, name }) => ({ value: id, label: name })),
  ]);
  let names = $derived(
    new Map(knownLabs.map(({ id, name }) => [id, name])),
  );
  let tiles = $derived(productTiles(knownLabs));
  let shown = <T extends { lab: string }>(items: T[] = []) =>
    items.filter((item) => !lab || item.lab === lab);
  let rumours = $derived(shown(tracker?.rumours));
  let months = $derived(byMonth(shown(tracker?.released)));
</script>

{#snippet tile(id: string)}
  <span
    class="tile"
    style:background={tiles.get(id)?.color}
    aria-hidden="true"
  >
    {tiles.get(id)?.label}
  </span>
{/snippet}

{#snippet missing(check: ListCheck | undefined, list: string, none: string)}
  {#if check?.updated}{none}
  {:else if check?.error}Couldn’t get {list}: {check.error}. Diffwire will try
    again.
  {:else}Getting {list}…{/if}
{/snippet}
{#snippet outdated(check: ListCheck | undefined, list: string)}
  {#if check?.updated && check.error}
    <p class="notice-text" role="status">
      Couldn’t update {list}: {check.error}. Showing the list from
      {longDay(check.updated)}.
    </p>
  {/if}
{/snippet}

<section class="models" aria-label="Models">
  <div class="bar">
    <strong class="truncate" class:mr-auto={!on}>Models</strong>
    {#if on}
      <div class="views mr-auto" role="group" aria-label="Show">
        {#each Object.entries(views) as [key, label]}
          <button
            class:active={view === key}
            aria-pressed={view === key}
            onclick={() => (view = key as keyof typeof views)}
          >
            {label}
          </button>
        {/each}
      </div>
      <Select.Root
        type="single"
        items={labOptions}
        value={lab || everyLab}
        onValueChange={(value) => (chosen = value === everyLab ? "" : value)}
      >
        <Select.Trigger
          class="outline select"
          aria-label={"Lab: " + (names.get(lab) ?? "All labs")}
        >
          {names.get(lab) ?? "All labs"}<ChevronDown />
        </Select.Trigger>
        <Select.Portal>
          <Select.Content class="popup options" align="end" sideOffset={6}>
            {#each labOptions as { value, label } (value)}
              <Select.Item {value} {label}>
                {#snippet children({ selected })}
                  {label}{#if selected}<Check />{/if}
                {/snippet}
              </Select.Item>
            {/each}
          </Select.Content>
        </Select.Portal>
      </Select.Root>
    {/if}
  </div>
  {#if !lib.prefs}
    <div class="scroll" aria-busy="true"></div>
  {:else if !on}
    <div class="empty models-intro">
      <Radar size={32} />
      <strong>Track AI models</strong>
      <p>
        See which models have been released, and which are rumoured, with the
        evidence behind each rumour.
      </p>
      <p>
        Diffwire will download two lists while it runs: released models from
        models.dev, and rumours from Diffwire’s GitHub repository. Neither is
        official.
      </p>
      <button class="active" onclick={() => lib.save({ track_models: "on" })}>
        Turn on model tracking
      </button>
    </div>
  {:else}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="scroll" tabindex="0" role="region" aria-label="Model list">
      <div class="models-page">
        {#if view !== "released"}
          <h2>Rumoured</h2>
          {@render outdated(tracker?.rumour_check, "the rumours")}
          <Tooltip.Provider delayDuration={300} disableCloseOnTriggerClick>
            <ul class="rumours">
              {#each rumours as rumour (rumour.id)}
                {@const rating = ratings[rumour.rating]}
                <li>
                  <div class="rumour-head">
                    {@render tile(rumour.lab)}
                    <h3>{rumour.name}</h3>
                    <small>{names.get(rumour.lab)}</small>
                    <Tooltip.Root>
                      <Tooltip.Trigger class="rating" data-rating={rumour.rating}>
                        <span class="meter" aria-hidden="true">
                          {#each [1, 2, 3, 4] as step}<i
                              class:filled={step <= rating.score}
                            ></i>{/each}
                        </span>
                        {rating.label}
                        <span class="sr-only">
                          , {rating.score} of 4. {rating.meaning}
                        </span>
                      </Tooltip.Trigger>
                      <Tooltip.Portal>
                        <Tooltip.Content
                          class="popup tip"
                          side="bottom"
                          align="end"
                          sideOffset={6}
                        >
                          {rating.meaning}
                        </Tooltip.Content>
                      </Tooltip.Portal>
                    </Tooltip.Root>
                  </div>
                  <p>{rumour.summary}</p>
                  <p class="expected">
                    <CalendarClock size={14} />
                    {#if rumour.expected}
                      <span>
                        {rumour.expected.text}
                        <small>according to {rumour.expected.who}</small>
                      </span>
                      {#if rumour.overdue}<span class="badge channel"
                          >Overdue</span
                        >{/if}
                    {:else}<small>No date given</small>{/if}
                  </p>
                  <ul class="evidence" aria-label="Evidence">
                    {#each rumour.evidence as item (item.url)}
                      <li>
                        <time datetime={item.date} title={longDay(item.date)}
                          >{shortDay(item.date)}</time
                        >
                        <span>
                          {#if item.kind === "denial"}<span class="badge channel"
                              >Denied</span
                            >
                          {/if}<strong>{item.who}</strong>: {item.text}
                          <a href={item.url} title={item.url}
                            >{website(item.url)}</a
                          >
                        </span>
                      </li>
                    {/each}
                  </ul>
                  <small class:notice-text={rumour.stale}>
                    Last looked into on {longDay(rumour.checked)}{rumour.stale
                      ? ", so it may be out of date"
                      : ""}
                  </small>
                </li>
              {:else}
                <li class="models-none">
                  {@render missing(
                    tracker?.rumour_check,
                    "the rumours",
                    "No rumours right now.",
                  )}
                </li>
              {/each}
            </ul>
          </Tooltip.Provider>
        {/if}
        {#if view !== "rumoured"}
          <h2>Released</h2>
          {@render outdated(tracker?.released_check, "the released models")}
          {#each months as { label, models } (label)}
            <h3 class="month">{label}</h3>
            <ul class="released">
              {#each models as model (`${model.lab}\0${model.name}`)}
                <li>
                  <time datetime={model.released}
                    >{shortDay(model.released)}</time
                  >
                  {@render tile(model.lab)}
                  <span class="released-name">
                    <strong>{model.name}</strong>
                    <small>{names.get(model.lab)}</small>
                    {#if model.preview}<span class="badge channel">Preview</span
                      >{/if}
                    {#if model.retired}<span class="badge custom">Retired</span
                      >{/if}
                    {#if model.open_weights}<span class="badge custom"
                        >Open weights</span
                      >{/if}
                  </span>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="models-none">
              {@render missing(
                tracker?.released_check,
                "the released models",
                "No models in the last 12 months.",
              )}
            </p>
          {/each}
          <p class="models-source">
            Released in the last 12 months, according to
            <a href="https://models.dev" title="https://models.dev"
              >models.dev</a
            >, a community list.
          </p>
        {/if}
      </div>
    </div>
  {/if}
</section>
