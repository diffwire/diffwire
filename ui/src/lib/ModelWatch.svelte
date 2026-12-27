<script lang="ts">
  import { tick } from "svelte";
  import Bell from "@lucide/svelte/icons/bell";
  import BellRing from "@lucide/svelte/icons/bell-ring";
  import { library as lib } from "./state.svelte";
  import { identity, type Model } from "./models";

  let { lab, model, row = false }: { lab: string; model?: Model; row?: boolean } = $props();
  let watch = $derived({ lab, key: model?.key ?? null });
  let watched = $derived(lib.modelIndex.watches.has(identity(watch)));
  let title = $derived((watched ? "Stop watching " : "Watch ") +
    (model?.name ?? lib.labNames.get(lab) + " models"));
  let busy = $state(false);
  let button = $state<HTMLButtonElement>();

  async function toggle() {
    if (busy) return;
    busy = true;
    try {
      await lib.watchModel(watch, !watched);
      // The row can leave the Watching view, and would take the focus with it.
      await tick();
      if (!button?.isConnected)
        document.querySelector<HTMLElement>('.views [aria-pressed="true"]')?.focus();
    } finally {
      busy = false;
    }
  }
</script>

<button
  bind:this={button}
  class="watch"
  class:row-bell={row}
  class:outline={!row}
  {title}
  aria-label={title}
  aria-pressed={watched}
  aria-disabled={busy}
  onclick={() => toggle().catch(lib.report)}
>
  {#if watched}<BellRing size={row ? 14 : 16} />{:else}<Bell size={row ? 14 : 16} />{/if}
  {#if !row}{watched ? "Watching" : "Watch"}{model ? "" : " lab"}{/if}
</button>
