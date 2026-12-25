<script lang="ts">
  import BadgeCheck from "@lucide/svelte/icons/badge-check";
  import { library } from "./state.svelte";
  import { highlightSegments } from "./markdown";
  import type { Source_Serialize as Source } from "./bindings";
  let {
    source,
    official = source.official,
    large = false,
    compact = false,
    highlight = null,
  }: {
    source: Source;
    /** For a note, which may come from an address the source no longer uses. */
    official?: boolean;
    large?: boolean;
    compact?: boolean;
    highlight?: RegExp | null;
  } = $props();
  let tile = $derived(library.tiles.get(source.id));
</script>

<span
  class="tile"
  class:large
  style:background={tile?.color}
  aria-hidden="true"
>
  {tile?.label}
</span>
<span class="truncate"
  >{#each highlightSegments(source.name, highlight) as part}{#if part.hit}<mark
        class="search-hit">{part.text}</mark
      >{:else}{part.text}{/if}{/each}</span
>
{#if !compact}
  {#if official}
    <span class="badge" title="Official">
      <BadgeCheck size={14} />
      <span class:sr-only={!large}>Official</span>
    </span>
  {:else}
    <span class="badge custom" title="Custom">Custom</span>
  {/if}
{/if}
