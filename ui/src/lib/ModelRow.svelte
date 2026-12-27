<script lang="ts">
  import { Tooltip } from "bits-ui";
  import { library as lib } from "./state.svelte";
  import { identity, longDay, ratings, shortDay, website, type Model, type OpenStory } from "./models";
  import { expected, meter, modelName, review, tags, tile } from "./ModelParts.svelte";
  import ModelWatch from "./ModelWatch.svelte";

  let { model, open, related = false }: { model: Model; open: OpenStory; related?: boolean } = $props();
  let lab = $derived(model.lab);
</script>

{#snippet dot()}
  {#if lib.modelIndex.dots.has(identity(model))}
    <span class="model-dot" role="img" aria-label="Unseen changes"></span>
  {/if}
{/snippet}

<li>
  {#if !related && "rating" in model}
    {@const rating = ratings[model.rating]}
    <div class="rumour-head">
      {@render dot()}
      {@render tile(lab)}
      <h3>{@render modelName(model, open)}</h3>
      <small>{lib.labNames.get(lab)}</small>
      <ModelWatch {model} {lab} row />
      <Tooltip.Root>
        <Tooltip.Trigger class="rating" data-rating={model.rating}>
          {@render meter(model.rating)}
          <span class="sr-only">, {rating.score} of 4. {rating.meaning}</span>
        </Tooltip.Trigger>
        <Tooltip.Portal>
          <Tooltip.Content class="popup tip" side="bottom" align="end" sideOffset={6}>
            {rating.meaning}
          </Tooltip.Content>
        </Tooltip.Portal>
      </Tooltip.Root>
    </div>
    <p>{model.summary}</p>
    {@render expected(model)}
    <ul class="evidence" aria-label="Evidence">
      {#each model.evidence as item (item.url)}
        <li>
          <time datetime={item.date} title={longDay(item.date)}>{shortDay(item.date)}</time>
          <span>
            {#if item.kind === "denial"}<span class="badge channel">Denied</span> {/if}
            <strong>{item.who}</strong>: {item.text}
            <a href={item.url} title={item.url}>{website(item.url)}</a>
          </span>
        </li>
      {/each}
    </ul>
    {@render review(model)}
  {:else}
    {@render dot()}
    {#if "released" in model}
      <time datetime={model.released}>{related ? longDay(model.released) : shortDay(model.released)}</time>
    {:else}<small>Rumoured</small>{/if}
    {#if !related}{@render tile(lab)}{/if}
    <span class="released-name">
      {@render modelName(model, open)}
      {#if !related}<small>{lib.labNames.get(lab)}</small>{/if}
      {@render tags(model)}
    </span>
    <ModelWatch {model} {lab} row />
  {/if}
</li>
