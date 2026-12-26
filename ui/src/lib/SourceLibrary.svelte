<script lang="ts">
  import { publicationDate } from "./format";
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import BadgeCheck from "@lucide/svelte/icons/badge-check";
  import Link2 from "@lucide/svelte/icons/link-2";
  import LoaderCircle from "@lucide/svelte/icons/loader-circle";
  import Search from "@lucide/svelte/icons/search";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import X from "@lucide/svelte/icons/x";
  import {
    commands,
    type DiscoverResult_Serialize as DiscoverResult,
    type Source_Serialize as Source,
  } from "./bindings";
  import { library as lib, request, errorMessage } from "./state.svelte";
  import {
    GITHUB_WARN_THRESHOLD,
    countGitHubSources,
    groupLibrarySources,
    starterSourceIds,
  } from "./library";
  import { productTiles } from "./tiles";

  let {
    mode,
    onAdvanced,
    onClose,
  }: {
    mode: "onboarding" | "add";
    onAdvanced?: (prefillUrl?: string) => void;
    onClose?: () => void;
  } = $props();

  const selected = new SvelteSet<string>(
    untrack(() =>
      mode === "onboarding" ? starterSourceIds(lib.sourceLibrary) : [],
    ),
  );
  let customSources = $state<Source[]>([]);
  let query = $state("");
  let linkInput = $state("");
  let discovering = $state(false);
  let discovered = $state<DiscoverResult | null>(null);
  let discoverError = $state("");
  let saving = $state(false);
  let saveError = $state("");

  let groups = $derived(groupLibrarySources(lib.sourceLibrary, query));
  let libraryTiles = $derived(productTiles(lib.sourceLibrary.sources));
  let libraryById = $derived(
    new Map(lib.sourceLibrary.sources.map((source) => [source.id, source])),
  );

  let selectedLibrarySources = $derived(
    Array.from(selected)
      .filter((id) => mode === "onboarding" || !lib.sources.has(id))
      .map((id) => libraryById.get(id))
      .filter((source): source is Source => !!source),
  );

  let selectedCount = $derived(
    selectedLibrarySources.length + customSources.length,
  );

  let githubCount = $derived.by(() => {
    const active: Source[] = [...selectedLibrarySources, ...customSources];
    if (mode === "add") {
      for (const existing of lib.catalog.sources) {
        if (existing.followed) active.push(existing);
      }
    }
    return countGitHubSources(active);
  });

  function toggle(id: string) {
    if (mode === "add" && lib.sources.has(id)) return;
    if (selected.has(id)) selected.delete(id);
    else selected.add(id);
  }

  function removeCustom(id: string) {
    customSources = customSources.filter((source) => source.id !== id);
  }

  async function findFeed(event: SubmitEvent) {
    event.preventDefault();
    const raw = linkInput.trim();
    if (!raw || discovering) return;
    discovering = true;
    discoverError = "";
    discovered = null;
    try {
      const result = await request(commands.discoverSource(raw));
      if (linkInput.trim() === raw) discovered = result;
    } catch (reason) {
      if (linkInput.trim() === raw) {
        discoverError = errorMessage(reason, "Could not inspect this URL.");
      }
    } finally {
      discovering = false;
    }
  }

  function acceptDiscovered(
    source: Source,
    libraryId: string | null,
  ) {
    if (libraryId) {
      if (!(mode === "add" && lib.sources.has(libraryId))) {
        selected.add(libraryId);
      }
    } else {
      customSources = [...customSources, source];
    }
    discovered = null;
    linkInput = "";
  }

  async function submitSelection() {
    if (saving) return;
    saving = true;
    saveError = "";
    try {
      const ids = selectedLibrarySources.map((source) => source.id);
      await lib.addFromLibrary(
        ids,
        $state.snapshot(customSources),
        mode === "onboarding",
      );
      if (mode === "add") onClose?.();
    } catch (reason) {
      saveError = errorMessage(reason, "Could not save selected sources.");
    } finally {
      saving = false;
    }
  }

  async function skipOnboarding() {
    if (saving) return;
    saving = true;
    saveError = "";
    try {
      await lib.addFromLibrary(starterSourceIds(lib.sourceLibrary), [], true);
    } catch (reason) {
      saveError = errorMessage(reason, "Could not add starter sources.");
    } finally {
      saving = false;
    }
  }
</script>

<div
  class="source-library"
  class:onboarding={mode === "onboarding"}
  data-testid={mode === "onboarding" ? "onboarding-picker" : "library-browser"}
>
  {#if mode === "onboarding"}
    <div class="library-header">
      <h1>Choose what to follow</h1>
      <p>
        Select products from the library or paste a link to any GitHub repo,
        RSS feed, or changelog page.
      </p>
    </div>
  {:else}
    <div class="line">
      <strong>Add from library</strong>
      <small>Select built-in sources or paste a link</small>
      <button
        type="button"
        class="outline ml-auto"
        disabled={saving}
        onclick={() => onAdvanced?.()}
      >
        Advanced
      </button>
    </div>
  {/if}

  <div class="library-tools">
    <div class="library-search">
      <Search size={14} />
      <input
        type="search"
        aria-label="Filter library sources"
        placeholder="Filter sources by name, vendor, or category…"
        bind:value={query}
      />
      {#if query}
        <button
          type="button"
          aria-label="Clear filter"
          onclick={() => (query = "")}
        >
          <X size={13} />
        </button>
      {/if}
    </div>

    <form class="paste-link" onsubmit={findFeed}>
      <Link2 size={14} />
      <input
        aria-label="Paste a link"
        placeholder="Paste a link (GitHub repo, RSS/Atom, or changelog URL)…"
        bind:value={linkInput}
        oninput={() => {
          discovered = null;
          discoverError = "";
        }}
      />
      <button
        type="submit"
        class="outline"
        disabled={discovering || !linkInput.trim()}
      >
        {#if discovering}
          <LoaderCircle size={14} class="spin" /> Checking…
        {:else}
          Find feed
        {/if}
      </button>
    </form>
  </div>

  {#if discoverError}
    <p class="library-alert" role="alert">{discoverError}</p>
  {/if}

  {#if discovered}
    <div class="discover-card">
      {#if discovered.kind === "no_feed"}
        {@const missing = discovered}
        <div class="line">
          <strong>No feed found</strong>
          <small class="truncate">{missing.message}</small>
          <button
            type="button"
            class="outline ml-auto"
            onclick={() => onAdvanced?.(missing.url)}
          >
            Open Advanced form
          </button>
          <button
            type="button"
            aria-label="Dismiss"
            onclick={() => (discovered = null)}
          >
            <X size={14} />
          </button>
        </div>
      {:else if discovered.kind === "already_following"}
        {@const existing = discovered}
        <div class="line">
          <strong>Already following {existing.name}</strong>
          <button
            type="button"
            class="ml-auto"
            aria-label="Dismiss"
            onclick={() => (discovered = null)}
          >
            <X size={14} />
          </button>
        </div>
      {:else}
        {@const found = discovered}
        {@const alreadyAdded =
          found.library_id
            ? mode === "add" && lib.sources.has(found.library_id)
            : customSources.some((item) =>
                item.repo && found.source.repo
                  ? item.repo.toLowerCase() === found.source.repo.toLowerCase()
                  : item.url !== null && item.url === found.source.url,
              )}
        <div class="line">
          <strong>{found.source.name}</strong>
          <small>{found.source.vendor}</small>
          {#if found.library_id}
            <span class="badge" title="Official">
              <BadgeCheck size={14} /> Official
            </span>
          {:else}
            <span class="badge custom">Custom</span>
          {/if}
          {#if alreadyAdded}
            <span class="badge custom ml-auto">Already added</span>
          {:else}
            <button
              type="button"
              class="active ml-auto"
              onclick={() => acceptDiscovered(found.source, found.library_id)}
            >
              {found.library_id
                ? selected.has(found.library_id)
                  ? "Selected"
                  : "Select"
                : "Include"}
            </button>
          {/if}
          <button
            type="button"
            aria-label="Dismiss preview"
            onclick={() => (discovered = null)}
          >
            <X size={14} />
          </button>
        </div>
        {#if found.entries.length > 0}
          <ul class="discover-preview">
            {#each found.entries as entry}
              <li>
                <span class="truncate">{entry.title}</span>
                {#if entry.version}<code>{entry.version}</code>{/if}
                <small>{publicationDate(entry)}</small>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}
    </div>
  {/if}

  <div class="library-list">
    {#if customSources.length > 0}
      <div class="library-group">
        <h3>Pasted links</h3>
        {#each customSources as source (source.id)}
          <label class="library-row">
            <input
              type="checkbox"
              checked={true}
              onchange={() => removeCustom(source.id)}
            />
            <span class="library-name truncate">{source.name}</span>
            <small class="library-vendor truncate">{source.vendor}</small>
            <span class="badge custom ml-auto">Custom</span>
          </label>
        {/each}
      </div>
    {/if}

    {#each groups as group (group.id)}
      <div class="library-group">
        <h3>{group.heading}</h3>
        {#each group.sources as source (source.id)}
          {@const tile = libraryTiles.get(source.id)}
          {@const added = mode === "add" && lib.sources.has(source.id)}
          {@const checked = added || selected.has(source.id)}
          <label class="library-row" class:added>
            <input
              type="checkbox"
              {checked}
              disabled={added || saving}
              onchange={() => toggle(source.id)}
            />
            <span
              class="tile"
              style:background={tile?.color}
              aria-hidden="true"
            >
              {tile?.label}
            </span>
            <span class="library-name truncate">{source.name}</span>
            <small class="library-vendor truncate">{source.vendor}</small>
            <span class="badge ml-auto" title="Official">
              <BadgeCheck size={14} /> Official
            </span>
            {#if added}
              <span class="badge custom">Added</span>
            {/if}
          </label>
        {/each}
      </div>
    {:else}
      <p class="library-empty">No library sources match “{query}”.</p>
    {/each}
  </div>

  {#if githubCount > GITHUB_WARN_THRESHOLD}
    <div class="library-warning" role="status">
      <TriangleAlert size={14} />
      <span>
        {githubCount} GitHub sources {mode === "add" ? "total" : "selected"}.
        Unauthenticated GitHub allows 60 requests/hour, so Diffwire checks these
        less often. First downloads may still reach the limit.
      </span>
    </div>
  {/if}

  {#if saveError}
    <p class="library-alert" role="alert">{saveError}</p>
  {/if}

  <div class="library-footer">
    <small>
      {selectedCount} selected · {githubCount} GitHub
      {githubCount === 1 ? "source" : "sources"}
    </small>
    {#if mode === "onboarding"}
      <button
        type="button"
        class="ml-auto"
        disabled={saving}
        onclick={skipOnboarding}
      >
        Skip
      </button>
      <button
        type="button"
        class="active"
        disabled={saving ||
          (selectedCount === 0 && lib.catalog.sources.length === 0)}
        onclick={submitSelection}
      >
        {saving ? "Starting…" : "Start following"}
      </button>
    {:else}
      <button
        type="button"
        class="ml-auto"
        disabled={saving}
        onclick={() => onClose?.()}
      >
        Cancel
      </button>
      <button
        type="button"
        class="active"
        disabled={saving || selectedCount === 0}
        onclick={submitSelection}
      >
        {saving
          ? "Adding…"
          : selectedCount > 0
            ? `Add ${selectedCount} ${selectedCount === 1 ? "source" : "sources"}`
            : "Add selected"}
      </button>
    {/if}
  </div>
</div>
