<script lang="ts">
  import { escapePattern } from "./actions";
  import { tick, untrack } from "svelte";
  import Mail from "@lucide/svelte/icons/mail";
  import MailOpen from "@lucide/svelte/icons/mail-open";
  import ExternalLink from "@lucide/svelte/icons/external-link";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import ShieldAlert from "@lucide/svelte/icons/shield-alert";
  import {
    commands,
    type ReleaseDetail_Serialize as ReleaseDetail,
    type ReleaseSummary_Serialize as ReleaseSummary,
    type Source_Serialize as Source,
    type TidySection_Serialize as TidySection,
  } from "./bindings";
  import { library as lib, request } from "./state.svelte";
  import { publication } from "./format";
  import {
    article,
    blockText,
    highlightMatches,
    highlightSegments,
    plainText,
    render,
    renderAll,
    searchableText,
    searchPrefixPattern,
    textBlocks,
  } from "./markdown";
  import type { Piece } from "./note-format";
  import Product from "./Product.svelte";
  import Version from "./Version.svelte";

  const SECTION_PREVIEW_LIMIT = 10;
  /** Elements this component adds around the text of a section and of an item. */
  const SECTION_NODES = 14;
  const ITEM_NODES = 3;

  type RenderedItem = {
    tags: string[];
    body: DocumentFragment;
  };
  type RenderedSection = {
    section: TidySection;
    visible: number;
    prose: DocumentFragment | null;
    runs: { items: RenderedItem[]; after: DocumentFragment | null }[];
  };

  let { row, source }: { row: ReleaseSummary; source: Source } = $props();
  let detail = $state<ReleaseDetail>();
  // The detail behind the text on screen, which stays up while a newer one renders.
  let rendered = $state.raw<ReleaseDetail>();
  let originalBody = $state<DocumentFragment>();
  let renderedSections = $state<RenderedSection[]>();
  // Stands in for the tidy sections of a note that is too large to format.
  let plainBody = $state<DocumentFragment>();
  let footerBody = $state<DocumentFragment>();
  let creditsBody = $state<DocumentFragment>();
  let expandedSections = $state<Record<string, boolean>>({});
  // Whether `detail` is the note as `row` now describes it, not one that a check has replaced.
  let upToDate = $state(false);
  let failed = $state(false);
  let overrideOriginal = $state<boolean | null>(null);
  let tidySetting = $derived(lib.prefs?.settings.tidy_notes !== "off");
  let canToggleOriginal = $derived(!!detail?.tidy.has_changes);
  let showOriginal = $derived(
    canToggleOriginal ? (overrideOriginal ?? !tidySetting) : !tidySetting,
  );
  let url = $derived(detail?.release.url ?? "");
  // Goes with `url`. The row can already describe a version that is still loading.
  let urlOfficial = $derived(detail?.official ?? row.official);
  let action = $derived(row.read_at ? "Mark as unread" : "Mark as read");
  let showCredits = $derived(!showOriginal && !!detail?.tidy.credits_markdown);
  let heading = $derived(
    showOriginal ? row.title : detail?.tidy.title || row.display_title,
  );
  let searchPattern = $derived(searchPrefixPattern(lib.filter.search));
  let emptyTidy = $derived(
    !showOriginal &&
      !!detail &&
      detail.tidy.sections.length === 0 &&
      !detail.tidy.footer_markdown,
  );
  let wholeBody = $derived(showOriginal ? originalBody : plainBody);
  let ready = $derived(
    wholeBody !== undefined || (!showOriginal && renderedSections !== undefined),
  );
  let creditsLabel = $derived(
    detail && detail.tidy.contributor_count > 0
      ? `Contributors (${detail.tidy.contributor_count})`
      : "Contributors",
  );

  function sectionKey(section: TidySection) {
    return section.kind === "publisher" ? `publisher:${section.title}` : section.kind;
  }

  function showSectionHeading(
    sections: RenderedSection[],
    section: TidySection,
  ) {
    return !(
      sections.length === 1 &&
      (section.kind === "other_changes" ||
        (section.kind === "highlights" && section.items.length === 0))
    );
  }

  $effect(() => {
    void row.id;
    void tidySetting;
    overrideOriginal = null;
  });
  $effect(() => {
    void row.id;
    expandedSections = {};
  });
  $effect(() => {
    let active = true;
    const id = row.id;
    // A check may have changed the open note.
    void row.fetched_at;
    void row.official;
    const shown = untrack(() => detail);
    if (shown?.id !== id) {
      detail = undefined;
      originalBody = undefined;
      renderedSections = undefined;
      plainBody = undefined;
      footerBody = undefined;
      creditsBody = undefined;
    }
    failed = false;
    upToDate = false;
    request(commands.getRelease(id))
      .then((loaded) => {
        if (!active) return;
        upToDate = true;
        if (
          shown?.id === id &&
          shown.release.content_hash === loaded.release.content_hash
        ) {
          // The hash leaves these out. Setting them in place keeps the rendered text.
          shown.release.url = loaded.release.url;
          shown.official = loaded.official;
          return;
        }
        footerBody = undefined;
        detail = loaded;
      })
      .catch((error) => {
        if (active) {
          failed = true;
          lib.report(error);
        }
      });
    return () => {
      active = false;
    };
  });
  $effect(() => {
    const current = detail;
    if (!current || !showOriginal) {
      originalBody = undefined;
      return;
    }
    const stopped = new AbortController();
    render(current.release.body_markdown, stopped.signal)
      .then((fragment) => {
        if (stopped.signal.aborted) return;
        originalBody = fragment;
        rendered = current;
      })
      .catch((error) => {
        if (stopped.signal.aborted) return;
        failed = true;
        lib.report(error);
      });
    return () => stopped.abort();
  });
  $effect(() => {
    const current = detail;
    const expanded = expandedSections;
    const target = reveal;
    // Reuse mounted fragments only. Removed items need fresh fragments on remount.
    const previous = untrack(() => renderedSections);
    const footer = untrack(() => footerBody);
    if (!current || showOriginal) {
      renderedSections = undefined;
      plainBody = undefined;
      footerBody = undefined;
      return;
    }
    // Too large to format: showing more of a section cannot change that.
    if (untrack(() => plainBody && rendered === current)) return;
    const stopped = new AbortController();
    const pieces: Piece[] = [];
    type Slot = DocumentFragment | number;
    const add = (markdown: string, inline = false): Slot =>
      pieces.push({ markdown, inline }) - 1;
    const shown = previous?.some((entry) => current.tidy.sections.includes(entry.section));
    let used = shown ? untrack(tidyNodes) : 0;
    const plan = current.tidy.sections.map((section) => {
      const prior = previous?.find((entry) => entry.section === section);
      const mounted = prior?.runs.flatMap((run) => run.items) ?? [];
      const limit = target?.kind === sectionKey(section) ? target.count : 0;
      const visible = expanded[sectionKey(section)]
        ? section.items
        : section.items.slice(0, Math.max(SECTION_PREVIEW_LIMIT, limit));
      if (!prior) used += SECTION_NODES;
      const items = visible.map((item, index) => {
        if (mounted[index]) return { tags: item.tags, body: mounted[index].body as Slot };
        used += ITEM_NODES + item.tags.length;
        return { tags: item.tags, body: add(item.markdown, true) };
      });
      const after: { offset: number; prose: Slot }[] = [];
      for (const [offset, markdown] of section.prose_after) {
        if (offset > items.length) break;
        const mountedProse = prior?.runs[after.length]?.after;
        if (!mountedProse) used += ITEM_NODES;
        after.push({ offset, prose: mountedProse ?? add(markdown) });
      }
      const prose = section.prose_markdown
        ? prior?.prose ?? add(section.prose_markdown)
        : null;
      return { section, prose, items, after };
    });
    const footerSlot = current.tidy.footer_markdown
      ? footer ?? add(current.tidy.footer_markdown)
      : undefined;
    renderAll(pieces, used, stopped.signal)
      .then((fragments) => {
        if (stopped.signal.aborted) return;
        rendered = current;
        if (!fragments) {
          renderedSections = undefined;
          footerBody = undefined;
          plainBody = plainText(current.release.body_markdown);
          return;
        }
        const body = (slot: Slot) => (typeof slot === "number" ? fragments[slot] : slot);
        plainBody = undefined;
        renderedSections = plan.map(({ section, prose, items, after }) => {
          const bodies = items.map((item) => ({ tags: item.tags, body: body(item.body) }));
          const runs: RenderedSection["runs"] = [];
          let start = 0;
          for (const { offset, prose } of after) {
            runs.push({ items: bodies.slice(start, offset), after: body(prose) });
            start = offset;
          }
          if (start < bodies.length) runs.push({ items: bodies.slice(start), after: null });
          return {
            section,
            prose: prose === null ? null : body(prose),
            runs,
            visible: bodies.length,
          };
        });
        footerBody = footerSlot === undefined ? undefined : body(footerSlot);
      })
      .catch((error) => {
        if (stopped.signal.aborted) return;
        failed = true;
        lib.report(error);
      });
    return () => stopped.abort();
  });
  $effect(() => {
    const creditsMd = showCredits ? detail?.tidy.credits_markdown : null;
    if (!creditsMd) {
      creditsBody = undefined;
      return;
    }
    const stopped = new AbortController();
    render(creditsMd, stopped.signal)
      .then((fragment) => {
        if (!stopped.signal.aborted) creditsBody = fragment;
      })
      .catch(lib.report);
    return () => stopped.abort();
  });
  $effect(() => {
    const delay = lib.prefs?.dwell_ms;
    if (
      !ready ||
      !upToDate ||
      rendered !== detail ||
      row.read_at ||
      !lib.focused ||
      lib.modal ||
      lib.pendingLink ||
      lib.feed.suppressed === row.id ||
      delay == null
    )
      return;
    const timer = setTimeout(() => lib.toggle(row).catch(lib.report), delay);
    return () => clearTimeout(timer);
  });
  let find = $state(false);
  let term = $state("");
  let input = $state<HTMLInputElement>();
  let paper: HTMLDivElement;
  let prose = $state<HTMLDivElement>();
  let tidyEl = $state<HTMLDivElement>();
  let creditsEl = $state<HTMLDivElement>();
  type Reveal = { kind: string; count: number };
  let reveal = $state<Reveal>();
  // One tail item per search hit. If it mounts without a Range, the next Reveal waits
  // for the user's next find step instead of expanding the list on its own.
  let requested = new Map<number, string>();
  let position = $state<number>();
  let found = $state<number>();
  let findOrigin: Element | null = null;
  // What the reader last scrolled to, so showing more of a section keeps its place.
  let scrolledTo: string | undefined;
  const itemText = new Map<string, string[]>();
  let textRead = $state(0);
  let localQuery = $derived(find ? term : "");

  $effect(() => {
    void localQuery;
    void lib.filter.search;
    void row.id;
    void showOriginal;
    position = undefined;
    found = undefined;
    scrolledTo = undefined;
    reveal = undefined;
    requested = new Map();
  });

  function tidyNodes() {
    if (!tidyEl) return 0;
    const marks = tidyEl.getElementsByTagName("mark").length;
    return tidyEl.getElementsByTagName("*").length - marks;
  }

  /** Markdown of what "Show all" would add, with the item count that shows it. */
  function* unmounted({ section, visible }: RenderedSection) {
    const after = new Map(section.prose_after);
    for (let i = visible; i < section.items.length; i++) {
      const item = section.items[i];
      const count = i + 1;
      const texts = [item.markdown, after.get(count)].filter((text) => !!text);
      yield { count, tags: item.tags, texts: texts as string[] };
    }
  }

  /** Text of unmounted items still to be read before they can be searched. */
  function unreadText() {
    const missing = new Set<string>();
    for (const entry of renderedSections ?? [])
      for (const { texts } of unmounted(entry))
        for (const text of texts) if (!itemText.has(text)) missing.add(text);
    return Array.from(missing);
  }

  let reading: Promise<void> | undefined;
  function readText(missing: string[]) {
    reading ??= searchableText(missing)
      .then((texts) => missing.forEach((text, index) => itemText.set(text, texts[index])))
      .finally(() => (reading = undefined));
    return reading;
  }

  function nth<T>(values: Iterable<T>, index: number) {
    for (const value of values) if (index-- === 0) return value;
  }

  type Hit = Reveal | { nodes: Text[]; start: number; end: number };

  // Interleave unmounted items at the Show all button in document order.
  // A hit in the tail requests just its prefix, then resolves to a real range
  // when the render effect publishes the new sections.
  function* matches(pattern: RegExp, root: HTMLElement): Generator<Hit> {
    for (const nodes of textBlocks(root, ".show-all")) {
      const parent = nodes[0].parentElement;
      if (parent?.matches(".show-all")) {
        const kind = parent.closest<HTMLElement>("[data-kind]")?.dataset.kind;
        const entry = renderedSections?.find((e) => sectionKey(e.section) === kind);
        if (!entry || !kind) continue;
        for (const { count, tags, texts } of unmounted(entry)) {
          for (const text of [...tags, ...texts.flatMap((text) => itemText.get(text) ?? [])]) {
            for (const _ of text.matchAll(pattern)) yield { kind, count };
          }
        }
        continue;
      }
      for (const match of blockText(nodes).matchAll(pattern))
        yield { nodes, start: match.index, end: match.index + match[0].length };
    }
  }

  function toRange({ nodes, start, end }: Exclude<Hit, Reveal>) {
    const range = new Range();
    let from = 0;
    for (const node of nodes) {
      const next = from + node.length;
      if (start >= from && start < next) range.setStart(node, start - from);
      if (end > from && end <= next) {
        range.setEnd(node, end - from);
        break;
      }
      from = next;
    }
    return range;
  }

  /** Line breaks in the source count as spaces. */
  function findPattern(value: string) {
    const pattern = escapePattern(value).replace(/\s+/g, "\\s+");
    // Starting only where the spaces do keeps a long run of them from being scanned repeatedly.
    return new RegExp(/^\s/.test(value) ? `(?<!\\s)${pattern}` : pattern, "gi");
  }

  $effect(() => {
    const query = lib.filter.search;
    const root = wholeBody ? prose : tidyEl;
    void textRead;
    if (!ready || !root) return;
    void renderedSections;
    void originalBody;
    highlightMatches(root, query);
    if (creditsEl && creditsBody) highlightMatches(creditsEl, query);
    const local = localQuery && position != null;
    const pattern = local ? findPattern(localQuery) : searchPrefixPattern(query);
    if (!pattern) return;
    const missing = unreadText();
    if (missing.length) {
      readText(missing).then(() => textRead++, lib.report);
      return;
    }
    const slot = local ? position ?? 0 : 0;
    let hit = nth(matches(pattern, local ? paper : root), slot);
    if (!hit && !local && creditsEl && creditsBody) hit = nth(matches(pattern, creditsEl), 0);
    if (!hit) return;
    if ("kind" in hit) {
      const key = `${hit.kind}:${hit.count}`;
      const earlier = requested.get(slot);
      if (earlier && earlier !== key) return;
      requested.set(slot, key);
      reveal = hit;
      return;
    }
    const range = toRange(hit);
    const element = range.startContainer.parentElement;
    const opened: HTMLDetailsElement[] = [];
    for (let el = element; el; el = el.parentElement) {
      if (el instanceof HTMLDetailsElement && !el.open) {
        el.open = true;
        opened.push(el);
      }
    }
    const target = `${local}:${position}`;
    if (scrolledTo !== target) element?.scrollIntoView({ block: "center" });
    scrolledTo = target;
    if (local) {
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
    }
    return () => {
      for (const el of opened) el.open = false;
    };
  });

  /** Whether links in the text on screen come from an Official note. */
  export function linksOfficial() {
    return !!detail?.official && !!rendered?.official;
  }

  export async function findText(open: boolean, back: boolean) {
    if (open || !find) {
      if (!find) findOrigin = document.activeElement;
      find = true;
      await tick();
      input?.focus();
      input?.select();
      return;
    }
    if (!term) return;
    for (let missing; (missing = unreadText()).length; ) await readText(missing);
    let count = 0;
    for (const _ of matches(findPattern(term), paper)) count++;
    found = count;
    if (!count) return;
    position = ((position ?? (back ? 0 : -1)) + (back ? -1 : 1) + count) % count;
  }

  function closeFind() {
    find = false;
    if (findOrigin instanceof HTMLElement) findOrigin.focus();
  }
</script>

{#snippet sectionItems(entry: RenderedSection)}
  {#if entry.prose}
    <div class="prose tidy-prose" use:article={entry.prose}></div>
  {/if}
  {#if entry.runs.length > 0}
    {#each entry.runs as run}
      <ul class="prose tidy-list">
        {#each run.items as item}
          <li class="tidy-item">
            {#each item.tags as tag}
              <span class="area-tag">{tag}</span>
            {/each}<span class="tidy-item-body" use:article={item.body}></span>
          </li>
        {/each}
      </ul>
      {#if run.after}
        <div class="prose tidy-prose" use:article={run.after}></div>
      {/if}
    {/each}
    {#if entry.visible < entry.section.items.length}
      <button
        type="button"
        class="show-all"
        onclick={() => {
          expandedSections = {
            ...expandedSections,
            [sectionKey(entry.section)]: true,
          };
        }}
      >
        Show all {entry.section.count} {entry.section.item_noun}
      </button>
    {/if}
  {/if}
{/snippet}

<article>
  <div class="bar">
    <Product {source} compact highlight={searchPattern} />
    <Version {row} highlight={searchPattern} />
    {#if canToggleOriginal}
      <button
        type="button"
        role="switch"
        class="switch ml-auto"
        aria-checked={showOriginal}
        title={showOriginal
          ? "Showing publisher's exact text"
          : "Switch to publisher's exact text"}
        onclick={() => (overrideOriginal = !showOriginal)}
      >
        <span class="switch-track" aria-hidden="true">
          <span class="switch-thumb"></span>
        </span>
        <span>Show original</span>
      </button>
    {/if}
    <button
      class:ml-auto={!canToggleOriginal}
      title={action}
      aria-label={action}
      onclick={() => lib.toggle(row).catch(lib.report)}
    >
      {#if row.read_at}<Mail />{:else}<MailOpen />{/if}<span class="wide">
        {action}
      </span>
    </button>
    <button
      class="outline"
      title={urlOfficial ? "Open official page" : "Open source page"}
      onclick={() => lib.openNoteLink(url || source.official_web_url, urlOfficial)}
    >
      Source <ExternalLink />
    </button>
  </div>
  {#if find}<div class="line">
      <input
        bind:this={input}
        aria-label="Find in reader"
        bind:value={term}
        onkeydown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            closeFind();
          }
          if (event.key === "Enter") findText(false, event.shiftKey);
        }}
      /><small role="status"
        >{found === undefined
          ? ""
          : found
            ? `${(position ?? 0) + 1} of ${found}`
            : "No matches"}</small
      ><button onclick={() => findText(false, false)}>Next</button><button
        onclick={closeFind}
      >
        Close
      </button>
    </div>{/if}
  <div class="scroll">
    <div class="paper" bind:this={paper}>
      <div class="byline">
        <Product {source} official={row.official} large highlight={searchPattern} /><small
          >{publication(row)}</small
        >
      </div>
      <h1>
        {#each highlightSegments(heading, searchPattern) as part}{#if part.hit}<mark
              class="search-hit">{part.text}</mark
            >{:else}{part.text}{/if}{/each}
      </h1>
      {#if ready}
        {#if wholeBody}
          <div class="prose" bind:this={prose} use:article={wholeBody}></div>
        {:else if emptyTidy}
          <p class="empty-note">
            No details were published for this release.
            <a href={url || source.official_web_url} title={url || source.official_web_url}>Source</a>
          </p>
        {:else if renderedSections}
          {#if detail?.tidy.partial_changes != null}
            <p class="partial-notes">
              Partial notes · {detail.tidy.partial_changes} changes available
              <a href={url || source.official_web_url} title={url || source.official_web_url}>Source</a>
            </p>
          {/if}
          <div class="tidy-sections" bind:this={tidyEl}>
            {#each renderedSections as entry (sectionKey(entry.section))}
              {#if entry.section.collapsed}
                <details
                  class="credits tidy-section tidy-collapsed"
                  data-kind={sectionKey(entry.section)}
                >
                  <summary>
                    <ChevronRight
                      class="credits-chevron"
                      size={14}
                      aria-hidden="true"
                    />
                    <span
                      >{entry.section.count > 0
                        ? `${entry.section.title} (${entry.section.count})`
                        : entry.section.title}</span
                    >
                  </summary>
                  <div class="tidy-collapsed-body">
                    {@render sectionItems(entry)}
                  </div>
                </details>
              {:else}
                <section
                  class="tidy-section"
                  data-kind={sectionKey(entry.section)}
                  data-emphasized={entry.section.emphasized
                    ? "true"
                    : undefined}
                >
                  {#if showSectionHeading(renderedSections, entry.section)}
                    <h2>
                      {#if entry.section.kind === "breaking_changes"}
                        <TriangleAlert size={15} aria-hidden="true" />
                      {:else if entry.section.kind === "security"}
                        <ShieldAlert size={15} aria-hidden="true" />
                      {/if}
                      <span>{entry.section.title}</span>
                      {#if entry.section.count > 0}
                        <span class="tidy-section-count"
                          >{entry.section.count}</span
                        >
                      {/if}
                    </h2>
                  {/if}
                  {@render sectionItems(entry)}
                </section>
              {/if}
            {/each}
            {#if footerBody}
              <div class="prose tidy-footer" use:article={footerBody}></div>
            {/if}
          </div>
        {/if}
        {#if showCredits && creditsBody}
          <details class="credits">
            <summary>
              <ChevronRight
                class="credits-chevron"
                size={14}
                aria-hidden="true"
              />
              <span>{creditsLabel}</span>
            </summary>
            <div
              class="prose credits-body"
              bind:this={creditsEl}
              use:article={creditsBody}
            ></div>
          </details>
        {/if}
      {:else if failed}
        <p>Could not load this note.</p>
      {:else}
        <div class="skeleton" aria-busy="true"></div>
      {/if}
    </div>
  </div>
</article>
