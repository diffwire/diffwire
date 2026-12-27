<script lang="ts">
  import CheckCheck from "@lucide/svelte/icons/check-check";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { library as lib } from "./state.svelte";
  import { detail, identity, longDay, shortDay, tally, type Change, type OpenStory } from "./models";
  import { modelName, tile } from "./ModelParts.svelte";

  let { changes, all, open, expanded = $bindable() }: {
    changes: Change[]; all: boolean; open: OpenStory; expanded: boolean;
  } = $props();
  let marking = $state(false);

  async function mark() {
    marking = true;
    try {
      await lib.seeChanges(changes, all);
    } finally {
      marking = false;
    }
  }
</script>

{#if changes.length}
  <section class="since" aria-label="Since your last visit">
    <div class="model-line">
      <button class="tally" aria-expanded={expanded} onclick={() => (expanded = !expanded)}>
        {#if expanded}<ChevronDown size={15} />{:else}<ChevronRight size={15} />{/if}
        <strong>Since your last visit</strong><small>{tally(changes)}</small>
      </button>
      <button class="model-action" disabled={marking} onclick={() => mark().catch(lib.report)}>
        <CheckCheck /> Mark seen
      </button>
    </div>
    {#if expanded}
      <ul class="changes">
        {#each changes as change (change.id)}
          {@const model = lib.modelIndex.models.get(identity(change))}
          <li>
            {@render tile(change.lab)}
            {#if model}{@render modelName(model, open, "change-" + change.id)}
            {:else}<strong>{change.name}</strong>{/if}
            <span class="detail">{detail(change, model)}</span>
            <time datetime={change.at} title={"Noticed on " + longDay(change.at)}>{shortDay(change.at)}</time>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
