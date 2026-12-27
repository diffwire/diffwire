<script module lang="ts">
  import CalendarClock from "@lucide/svelte/icons/calendar-clock";
  import { library as lib } from "./state.svelte";
  import { identity, longDay, ratings, type Model, type OpenStory, type RatedRumour } from "./models";

  export { tile, modelName, meter, expected, review, tags };
</script>

{#snippet tile(lab: string, large = false)}
  {@const mark = lib.labTiles.get(lab)}
  <span class="tile" class:large style:background={mark?.color} aria-hidden="true">{mark?.label}</span>
{/snippet}

{#snippet modelName(model: Model, open: OpenStory, prefix = "list")}
  {@const id = prefix + "-" + encodeURIComponent(identity(model))}
  <button
    {id}
    class="model-name"
    title={"Open the story of " + model.name}
    onclick={() => open(model, id)}
  >{model.name}</button>
{/snippet}

{#snippet meter(value: RatedRumour["rating"])}
  {@const rating = ratings[value]}
  <span class="meter" aria-hidden="true">
    {#each [1, 2, 3, 4] as step}<i class:filled={step <= rating.score}></i>{/each}
  </span>
  {rating.label}
{/snippet}

{#snippet expected(model: Pick<RatedRumour, "expected"> & { overdue?: boolean })}
  <p class="expected">
    <CalendarClock size={14} />
    {#if model.expected}
      <span>{model.expected.text} <small>according to {model.expected.who}</small></span>
      {#if model.overdue}<span class="badge channel">Overdue</span>{/if}
    {:else}<small>No date given</small>{/if}
  </p>
{/snippet}

{#snippet review(model: RatedRumour)}
  <small class:notice-text={model.stale}>
    Last looked into on {longDay(model.checked)}{model.stale ? ", so it may be out of date" : ""}
  </small>
{/snippet}

{#snippet tags(model: Model)}
  {#if "released" in model}
    {#if model.preview}<span class="badge channel">Preview</span>{/if}
    {#if model.retired}<span class="badge custom">Retired</span>{/if}
    {#if model.open_weights}<span class="badge custom">Open weights</span>{/if}
  {/if}
{/snippet}
