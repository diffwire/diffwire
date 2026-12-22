<script lang="ts">
  import type { Preview_Serialize as Preview, ImportMode } from "./bindings";
  import { trustLabel } from "./format";
  let {
    preview,
    apply,
    cancel,
    busy,
    waiting = false,
  }: {
    preview: Preview;
    apply: (mode: ImportMode) => void;
    cancel: () => void;
    busy: boolean;
    waiting?: boolean;
  } = $props();
  let mode = $state<ImportMode>("Merge");
</script>

<div class="line">
  <strong>Import preview</strong><select
    class="ml-auto"
    aria-label="Import mode"
    bind:value={mode}
  >
    <option>Merge</option><option>Replace</option>
  </select>
</div>
<p>
  {mode === "Merge"
    ? "Update matching IDs and keep other records."
    : "Remove absent categories and sources, including saved releases for removed sources."}
</p>
<div class="stats">
  {#each [[preview.summary.added, "Added"], [preview.summary.changed, "Changed"], [mode === "Merge" ? 0 : preview.summary.removed, "Removed"]] as [count, label]}
    <div><strong>{count}</strong> {label}</div>
  {/each}
</div>
<div class="records">
  {#each preview.catalog.sources as source}<div class="line">
      <strong>{source.name}</strong><small class="truncate">
        {source.repo ?? source.url}
      </small><small class="ml-auto">
        {trustLabel(source)}
      </small>
    </div>{/each}
</div>
<hr />
<div class="line">
  {#if waiting}<small role="status">Saving after the current check…</small>{/if}
  <button class="ml-auto" disabled={busy} onclick={cancel}>Cancel</button><button
    class="active"
    disabled={busy}
    onclick={() => apply(mode)}
  >
    Apply {mode}
  </button>
</div>
