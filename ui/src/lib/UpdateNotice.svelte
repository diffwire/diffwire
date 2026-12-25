<script lang="ts">
  import { Popover } from "bits-ui";
  import CircleArrowUp from "@lucide/svelte/icons/circle-arrow-up";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { onMount } from "svelte";
  import { library as lib } from "./state.svelte";
  import {
    describe,
    noticeLabel,
    updates as shared,
    type AppUpdates,
  } from "./updates.svelte";
  let { updates = shared }: { updates?: AppUpdates } = $props();
  let open = $state(false);
  let update = $derived(updates.notice);
  let alert = $derived(
    updates.error || (update?.phase === "failed" ? update.message : ""),
  );
  onMount(() => {
    updates.start().catch(lib.report);
  });
  function later() {
    updates.later();
    open = false;
  }
</script>

{#if update}
  {@const label = noticeLabel(update)}
  <Popover.Root bind:open>
    <Popover.Trigger
      class="nav active update"
      data-phase={update.phase}
      aria-label={label +
        (update.phase === "downloading" && update.percent !== null
          ? ", " + update.percent + "% downloaded"
          : "")}
    >
      {#if update.phase === "failed"}<TriangleAlert />{:else}<CircleArrowUp
        />{/if}
      <span class="truncate">{label}</span>
      {#if update.phase === "downloading" && update.percent !== null}<small
          class="count"
        >
          {update.percent}%
        </small>{/if}
    </Popover.Trigger>
    <Popover.Portal>
      <Popover.Content
        class="popup update-details"
        side="right"
        align="end"
        sideOffset={8}
        aria-label="App update"
      >
        <strong>Diffwire {update.version}</strong>
        <small>You have version {updates.current}</small>
        {#if update.phase !== "failed" && update.notes}<p class="notes">
            {update.notes}
          </p>{/if}
        {#if update.phase === "downloading"}
          <progress
            max="100"
            value={update.percent ?? undefined}
            aria-label="Download progress"
          ></progress>
        {/if}
        {#if alert}<p role="alert">{alert}</p>
        {:else}<small aria-live="polite">{describe(update)}</small>{/if}
        {#if update.phase === "ready"}<small>
            Diffwire will close, install the update and reopen.
          </small>{/if}
        <div class="line">
          <button class="ml-auto" onclick={later}>Later</button>
          {#if update.phase === "ready"}<button
              class="active"
              onclick={() => updates.restart()}
              disabled={updates.restarting}
            >
              Restart to update
            </button>{:else if update.phase === "failed"}<button
              class="active"
              onclick={() => updates.check()}
              disabled={updates.checking}
            >
              Retry
            </button>{/if}
        </div>
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>
{/if}
