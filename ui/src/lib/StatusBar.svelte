<script lang="ts">
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import X from "@lucide/svelte/icons/x";
  import { all, library as lib } from "./state.svelte";
  import { feedCount, nextCheckLabel, problemCountLabel } from "./format";

  const feed = lib.feed;
  let failingSources = $derived(
    lib.catalog.sources.filter(
      (source) =>
        source.followed &&
        lib.health.sources.some(
          (state) => state.source_id === source.id && !!state.last_error,
        ),
    ),
  );
  let problemText = $derived(problemCountLabel(failingSources.length));
  let nextCheck = $derived(
    nextCheckLabel(
      lib.health.next_check,
      lib.prefs?.settings.poll_interval_minutes,
      lib.now,
    ),
  );
</script>

<footer>
  <div class="footer-left">
    {#if lib.error}
      <span class="footer-error" role="alert">
        <button
          aria-label={"Dismiss error: " + lib.error}
          onclick={() => (lib.error = "")}
        >
          <span class="truncate">{lib.error}</span>
          <X size={13} />
        </button>
      </span>
    {:else}
      <span class="footer-notice" role="status" aria-live="polite">
        {lib.notice}
      </span>
    {/if}
  </div>
  <div class="footer-right">
    {#if problemText && failingSources.length}
      <button
        class="footer-problem"
        title={failingSources.map((source) => source.name).join(", ")}
        onclick={() => lib.show({ ...all, source_id: failingSources[0].id })}
      >
        <TriangleAlert size={13} />
        {problemText}
      </button>
    {/if}
    {#if nextCheck}
      <span class="footer-next">{nextCheck}</span>
    {/if}
    {#if feed.page && !lib.showingModels}
      <span class="footer-counts">
        {feedCount(feed.page.total, feed.page.unread)}
      </span>
    {/if}
    <button
      class="footer-help"
      title="Keyboard shortcuts (?)"
      aria-label="Keyboard shortcuts"
      onclick={() => lib.openSettings("shortcuts")}
    >
      ?
    </button>
  </div>
</footer>
