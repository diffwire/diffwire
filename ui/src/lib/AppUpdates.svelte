<script lang="ts">
  import { onMount } from "svelte";
  import { library as lib } from "./state.svelte";
  import {
    describe,
    updates as shared,
    type AppUpdates,
  } from "./updates.svelte";
  let { updates = shared }: { updates?: AppUpdates } = $props();
  let status = $derived(updates.status);
  let busy = $derived(
    updates.checking ||
      status.phase === "checking" ||
      status.phase === "downloading",
  );
  onMount(() => {
    updates.start().catch(lib.report);
  });
</script>

<div class="line">
  <div class="mr-auto grid">
    <span>Diffwire {updates.current} (beta)</span>
    {#if updates.error}<small role="alert">{updates.error}</small>
    {:else}<small aria-live="polite">{describe(status)}</small>{/if}
  </div>
  {#if status.phase === "ready"}<button
      class="active"
      onclick={() => updates.restart()}
      disabled={updates.restarting}
    >
      Restart to update
    </button>{:else}<button
      class="outline"
      disabled={busy}
      onclick={() => updates.check()}
    >
      {updates.checking ? "Checking…" : "Check for updates"}
    </button>{/if}
</div>
