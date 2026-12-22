<script lang="ts">
  import type { ReleaseSummary_Serialize as ReleaseSummary } from "./bindings";
  import { channelLabel, publication, versionLabel } from "./format";
  import { highlightSegments } from "./markdown";
  let {
    row,
    highlight = null,
  }: { row: ReleaseSummary; highlight?: RegExp | null } = $props();
  let version = $derived(row.version?.trim());
  let channel = $derived(channelLabel(row.channel));
</script>

<code
  class:estimated={!version && row.published_at_estimated}
  title={version ? undefined : publication(row)}
>
  {#if version && highlight}{#each highlightSegments(version, highlight) as part}{#if part.hit}<mark
          class="search-hit">{part.text}</mark
        >{:else}{part.text}{/if}{/each}{:else}{versionLabel(row)}{/if}
</code>
{#if channel}
  <span class="badge channel" title={channel + " release"}>{channel}</span>
{/if}
