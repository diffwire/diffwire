<script lang="ts">
  import { onMount } from "svelte";
  import { snow } from "./season.svelte";

  // The app can stay open across the season's first or last day.
  onMount(() => {
    snow.check();
    const timer = setInterval(() => snow.check(), 60 * 60 * 1000);
    return () => clearInterval(timer);
  });

  // Spread positions and timings without randomness.
  const flakes = Array.from(
    { length: 41 },
    (_, i) =>
      `left:${(i * 73) % 101}%;animation-delay:-${(i * 1.29) % 9}s;animation-duration:${5 + (i % 6)}s`,
  );
</script>

{#if snow.season && snow.on}
  <div class="snow" aria-hidden="true">
    {#each flakes as style, i (i)}<i {style}></i>{/each}
  </div>
{/if}
