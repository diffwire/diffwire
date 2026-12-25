<script lang="ts">
  import { tick, untrack } from "svelte";
  import { Dialog } from "bits-ui";
  import CheckCheck from "@lucide/svelte/icons/check-check";
  import ListFilter from "@lucide/svelte/icons/list-filter";
  import Inbox from "@lucide/svelte/icons/inbox";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import Product from "./Product.svelte";
  import Version from "./Version.svelte";
  import { highlightSegments, searchPrefixPattern } from "./markdown";
  import { all, library as lib } from "./state.svelte";
  import { publication, exact, statusLabel } from "./format";
  const feed = lib.feed;
  let tidySetting = $derived(lib.prefs?.settings.tidy_notes !== "off");
  let highlight = $derived(searchPrefixPattern(lib.filter.search));
  let problem = $derived(
    lib.health.sources.find(
      (state) =>
        state.last_error &&
        (lib.filter.source_id
          ? state.source_id === lib.filter.source_id
          : lib.health.targets.includes(state.source_id)),
    ),
  );
  let source = $derived(lib.sources.get(problem?.source_id ?? ""));
  let canMarkAll = $derived(
    !feed.loading &&
      !!feed.page &&
      feed.rows.length > 0 &&
      (!!feed.page.next || feed.rows.some((row) => !row.read_at)),
  );
  let divider = $derived(
    lib.previous
      ? feed.rows.findLastIndex(
          (row) => Date.parse(row.first_seen_at) > Date.parse(lib.previous!),
        )
      : -1,
  );

  // Mount rows in groups, keeping an extra group above and below the viewport.
  const height = 124;
  const group = 12;
  let list = $state<HTMLDivElement>();
  let start = $state(0);
  let visibleHeight = $state(0);
  let end = $derived(
    Math.min(
      feed.rows.length,
      start + Math.ceil(visibleHeight / height) + 3 * group,
    ),
  );
  let tabStop = $derived(
    feed.rows.slice(start, end).some((row) => row.id === feed.selected)
      ? feed.selected
      : feed.rows[start]?.id,
  );
  function offset(index: number) {
    return index * height + (divider >= 0 && index > divider ? 31 : 0);
  }
  function scroll() {
    if (!list) return;
    const top = list.scrollTop;
    start = Math.max(0, Math.floor(top / (height * group)) - 1) * group;
    if (top + list.clientHeight > list.scrollHeight - 650) more();
  }
  function bringIntoView(id?: string) {
    const index = feed.rows.findIndex((row) => row.id === id);
    if (index < 0 || !list) return false;
    const top = offset(index);
    if (top < list.scrollTop) list.scrollTop = top;
    if (top + height > list.scrollTop + list.clientHeight)
      list.scrollTop = top + height - list.clientHeight;
    return true;
  }
  export async function focusRow(id: string) {
    if (!bringIntoView(id)) return;
    scroll();
    await tick();
    document.getElementById("row-" + id)?.focus({ preventScroll: true });
  }
  $effect(() => {
    const page = feed.page;
    if (list) {
      start = 0;
      if (page) {
        list.scrollTop = 0;
        // A search result opened from the palette can be further down.
        untrack(() => bringIntoView(feed.selected));
      }
    }
  });
  function more() {
    if (!lib.modal) feed.load(lib.filter, true).catch(lib.report);
  }
</script>

<section aria-label="Release feed">
  <div class="bar">
    <strong class="truncate">{lib.title}</strong>
    {#if lib.filter.search}<small aria-live="polite">
        {feed.rows.length}{feed.page?.next ? "+" : ""} results
      </small>{/if}
    <button
      class="ml-auto"
      title="Unread only"
      aria-label="Unread only"
      aria-pressed={lib.filter.unread_only}
      onclick={() =>
        lib.show({ ...lib.filter, unread_only: !lib.filter.unread_only })}
    >
      <ListFilter />
    </button>
    <button
      title="Mark all as read"
      aria-label="Mark all as read"
      disabled={!canMarkAll}
      onclick={() => lib.confirm().catch(lib.report)}
    >
      <CheckCheck />
    </button>
    <Dialog.Root
      open={lib.modal === "markAll"}
      onOpenChange={(open) => {
        if (!open && lib.modal === "markAll") lib.modal = null;
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay class="shade" />
        <Dialog.Content class="dialog">
          <Dialog.Title>Mark all as read?</Dialog.Title>
          <Dialog.Description>
            Mark {lib.markAllCount}
            {lib.markAllCount === 1 ? "release" : "releases"} in {lib.title}{lib
              .filter.search
              ? " matching “" + lib.filter.search + "”"
              : ""} as read?
          </Dialog.Description>
          <div class="flex justify-end gap-2">
            <Dialog.Close>Cancel</Dialog.Close>
            <button
              class="outline"
              onclick={() => {
                lib.modal = null;
                lib.markAll().catch(lib.report);
              }}
            >
              Mark all as read
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  </div>
  {#if problem && source}
    <div
      class="notice"
      title={problem.last_error +
        " · Last success " +
        exact(problem.last_success_at)}
    >
      <div class="flex items-center gap-2">
        <TriangleAlert />{source.name} · {statusLabel(problem.last_status)}
      </div>
      {#if feed.rows.length}Showing saved notes{/if}
      <div class="flex">
        <button onclick={() => lib.refresh({ ...all, source_id: source!.id })}>
          Retry
        </button><button onclick={() => lib.open(source!.official_web_url)}>
          Open in browser
        </button>
      </div>
    </div>
  {/if}
  {#if lib.changed}<button class="jump" onclick={() => lib.show(lib.filter)}>
      Jump to newest ↑
    </button>{/if}
  {#key lib.filter}
    <div
      class="scroll"
      bind:this={list}
      bind:clientHeight={visibleHeight}
      onscroll={scroll}
    >
      <div style:height={offset(start) + "px"}></div>
      {#each feed.rows.slice(start, end) as row, index (row.id)}
        {@const product = lib.sources.get(row.source_id)}
        {#if product}
          <button
            class="item"
            id={"row-" + row.id}
            class:unread={!row.read_at}
            aria-current={feed.selected === row.id}
            style:height={height + "px"}
            tabindex={tabStop === row.id ? 0 : -1}
            onclick={() => feed.select(row.id)}
          >
            <span class="row">
              {#if !row.read_at}<span class="sr-only">Unread</span>{/if}
              <Product source={product} official={row.official} {highlight} />
              <small
                class:estimated={row.published_at_estimated}
                title={publication(row)}
              >
                {publication(row, lib.now)}
              </small>
            </span>
            <span class="row meta">
              <Version {row} {highlight} />
              {#if product.categories.length}
                <span class="truncate">
                  {lib.categories.get(product.categories[0])?.label}
                </span>
                {#if product.categories.length > 1}+{product.categories.length -
                    1}{/if}
              {/if}
            </span>
            <span class="excerpt">
              {#each highlightSegments(row.excerpt || (tidySetting ? row.display_title : row.title), highlight) as part}{#if part.hit}<mark
                    class="search-hit">{part.text}</mark
                  >{:else}{part.text}{/if}{/each}
            </span>
          </button>
        {/if}
        {#if start + index === divider}<div class="divider">
            New since last visit ↑
          </div>{/if}
      {:else}
        {#if feed.failed}
          <div class="empty">
            <TriangleAlert /><strong>Could not load releases</strong>
            <button class="outline" onclick={() => lib.show(lib.filter)}>
              Retry
            </button>
          </div>
        {:else if !feed.loading && lib.prefs}
          <div class="empty">
            <Inbox /><strong>
              {lib.filter.search
                ? "No results"
                : lib.filter.unread_only
                  ? "You’re all caught up"
                  : lib.filter.category_id || lib.filter.source_id
                    ? "No results"
                    : "Welcome to Diffwire"}
            </strong>
            {#if lib.filter.unread_only && !lib.filter.search}
              <p>New releases will appear here.</p>
            {/if}
            {#if lib.filter.search || lib.filter.unread_only || lib.filter.category_id || lib.filter.source_id}<button
                class="outline"
                onclick={() =>
                  lib.show(
                    !lib.filter.search && lib.filter.unread_only
                      ? { ...lib.filter, unread_only: false }
                      : all,
                  )}
              >
                {lib.filter.search ? "Clear filters" : "Show all releases"}
              </button>
            {:else}<p>
                {lib.progress.pending.length
                  ? "Checking your sources…"
                  : "Refresh to load your first releases."}
              </p>
              <button class="outline" onclick={() => lib.refresh(all)}>
                Refresh
              </button>{/if}
          </div>
        {/if}
      {/each}
      <div style:height={offset(feed.rows.length) - offset(end) + "px"}></div>
      {#if feed.loading || !lib.prefs}{#each Array(5) as _}<div
            class="skeleton"
            aria-busy="true"
          ></div>{/each}
      {:else if feed.page?.next}<button class="jump w-full" onclick={more}>
          Load more
        </button>{/if}
    </div>
  {/key}
</section>
