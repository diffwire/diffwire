<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { Dialog } from "bits-ui";
  import Layers from "@lucide/svelte/icons/layers";
  import Search from "@lucide/svelte/icons/search";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Minus from "@lucide/svelte/icons/minus";
  import Square from "@lucide/svelte/icons/square";
  import X from "@lucide/svelte/icons/x";
  import Copy from "@lucide/svelte/icons/copy";
  import Sidebar from "./lib/Sidebar.svelte";
  import FeedList from "./lib/FeedList.svelte";
  import Reader from "./lib/Reader.svelte";
  import Models from "./lib/Models.svelte";
  import SourceLibrary from "./lib/SourceLibrary.svelte";
  import { all, library as lib, request } from "./lib/state.svelte";
  import { commands } from "./lib/bindings";
  import { checkStatus, exact } from "./lib/format";
  import { keyAction, debounce, reloadKey } from "./lib/actions";
  import { newSource } from "./lib/catalog";
  import {
    clampFeedWidth,
    feedWidthBounds,
    loadFeedWidth,
    saveFeedWidth,
    stepFeedWidth,
  } from "./lib/splitter";
  import Palette from "./lib/Palette.svelte";
  import Settings from "./lib/Settings.svelte";
  import StatusBar from "./lib/StatusBar.svelte";
  import Snow from "./lib/Snow.svelte";
  let search = $state<HTMLInputElement>();
  let query = $state("");
  const applySearch = debounce((value) => {
    const search = value.trim() || null;
    if (query !== value) return;
    // The models have no search of their own: this one leaves them for all the releases.
    if (lib.showingModels) {
      if (search) lib.show({ ...all, search }, false);
    } else if (search !== lib.filter.search)
      lib.show({ ...lib.filter, search }, false);
  });
  $effect(() => {
    const applied = lib.showingModels ? "" : lib.filter.search ?? "";
    // Keep the space someone just typed between two words.
    if (untrack(() => query).trim() !== applied) query = applied;
  });
  function clear() {
    query = "";
    applySearch("");
  }
  function cycle(back: boolean) {
    const regions = ["header", "nav", "main > section", "main > article"]
      .map((selector) => document.querySelector(selector))
      .filter((region) => !!region);
    const current = regions.findIndex((region) =>
      region.contains(document.activeElement),
    );
    regions[(current + (back ? -1 : 1) + regions.length) % regions.length]
      ?.querySelector<HTMLElement>("input,button:not(:disabled)")
      ?.focus();
  }
  let reader = $state<Reader>();
  let list = $state<FeedList>();
  let mainEl = $state<HTMLElement>();
  let savedWidth = $state<number | null>(loadFeedWidth());
  let mainWidth = $state(1280);
  let sidebarWidth = $state(230);
  let measuredFeedWidth = $state(350);
  let dragging = $state(false);
  let dragStartX = 0;
  let dragStartWidth = 0;
  let bounds = $derived(feedWidthBounds(mainWidth, sidebarWidth));
  let effectiveFeedWidth = $derived(
    savedWidth === null
      ? null
      : clampFeedWidth(savedWidth, mainWidth, sidebarWidth),
  );
  let ariaFeedWidth = $derived(
    effectiveFeedWidth ?? Math.round(measuredFeedWidth),
  );
  function measurePanes() {
    if (!mainEl) return;
    mainWidth = mainEl.clientWidth || mainWidth;
    const aside = mainEl.querySelector("aside");
    if (aside) sidebarWidth = aside.getBoundingClientRect().width;
    const section = mainEl.querySelector(":scope > section:not(.models)");
    if (section) measuredFeedWidth = section.getBoundingClientRect().width;
  }
  function startDrag(event: PointerEvent) {
    if (event.button !== 0) return;
    event.preventDefault();
    measurePanes();
    dragging = true;
    dragStartX = event.clientX;
    dragStartWidth = effectiveFeedWidth ?? measuredFeedWidth;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }
  function moveDrag(event: PointerEvent) {
    if (!dragging) return;
    savedWidth = clampFeedWidth(
      dragStartWidth + (event.clientX - dragStartX),
      mainWidth,
      sidebarWidth,
    );
  }
  function endDrag() {
    if (!dragging) return;
    dragging = false;
    if (effectiveFeedWidth !== null) saveFeedWidth(effectiveFeedWidth);
  }
  function resetDivider() {
    savedWidth = null;
    saveFeedWidth(null);
    requestAnimationFrame(measurePanes);
  }
  function dividerKey(event: KeyboardEvent) {
    measurePanes();
    const next = stepFeedWidth(
      event.key,
      effectiveFeedWidth ?? measuredFeedWidth,
      mainWidth,
      sidebarWidth,
      event.shiftKey,
    );
    if (next === null) return;
    event.preventDefault();
    savedWidth = next;
    saveFeedWidth(next);
  }
  $effect(() => {
    document.body.classList.toggle("resizing", dragging);
    return () => document.body.classList.remove("resizing");
  });
  const app = getCurrentWindow();
  const feed = lib.feed;
  const progress = lib.progress;
  const system = matchMedia("(prefers-color-scheme:light)");
  let systemLight = $state(system.matches);
  let light = $derived(
    lib.prefs?.settings.theme === "light" ||
      (lib.prefs?.settings.theme === "system" && systemLight),
  );
  let maximized = $state(false);
  let source = $derived(lib.sources.get(feed.current?.source_id ?? ""));
  /** What the header's status and Refresh button act on: the models or every source. */
  let checks = $derived(
    lib.showingModels
      ? {
          shown: lib.prefs?.settings.track_models === "on",
          checked: lib.modelsChecked,
          busy: lib.checkingModels,
          text: lib.checkingModels
            ? "Checking…"
            : checkStatus(0, 0, lib.modelsChecked, lib.now),
          hint: "Check for new rumours and released models",
          refresh: () => lib.refreshModels(true),
        }
      : {
          shown: true,
          checked: lib.health.checked,
          busy: !!progress.pending.length,
          text: checkStatus(
            progress.pending.length,
            progress.total,
            lib.health.checked,
            lib.now,
          ),
          hint: "Check every source for new releases",
          refresh: () => lib.refresh(all),
        },
  );
  $effect(() => {
    document.documentElement.dataset.theme = light ? "light" : "dark";
  });
  $effect(() => {
    commands.setModelsOpen(lib.showingModels).catch(lib.report);
  });
  function focus() {
    lib.focused = document.hasFocus() && !document.hidden;
  }
  function resized() {
    app
      .isMaximized()
      .then((value) => (maximized = value))
      .catch(lib.report);
  }
  $effect(() => {
    const el = mainEl;
    if (!el) return;
    measurePanes();
    const observer = new ResizeObserver(measurePanes);
    observer.observe(el);
    return () => observer.disconnect();
  });
  onMount(() => {
    system.onchange = () => (systemLight = system.matches);
    const clock = setInterval(() => (lib.now = Date.now()), 15000);
    resized();
    lib.start().catch(lib.report);
    return () => {
      clearInterval(clock);
    };
  });
  function links(event: MouseEvent) {
    // A right click also arrives as auxclick.
    if (event.defaultPrevented || (event.type === "auxclick" && event.button !== 1))
      return;
    const anchor = event.target instanceof Element && event.target.closest("a");
    if (anchor) {
      event.preventDefault();
      if (!anchor.hasAttribute("href")) return;
      if (anchor.closest("article")) {
        // An image control also names its website. Only the publisher's words are checked.
        const text = (anchor.querySelector(".media bdi") ?? anchor).textContent ?? "";
        lib.openNoteLink(anchor.href, reader?.linksOfficial() ?? false, text);
        return;
      }
      lib.open(anchor.href);
    }
  }
  async function keyboard(event: KeyboardEvent) {
    const reload = reloadKey(event);
    if (reload) event.preventDefault();
    if (
      lib.modal ||
      lib.needsOnboarding ||
      lib.pendingLink ||
      document.querySelector('[role="menu"]')
    )
      return;
    const action = reload
      ? "refresh"
      : keyAction(event, lib.prefs?.settings.single_keys !== "disabled");
    if (!action) return;
    const { target } = event;
    if (action === "escape") {
      if (lib.showingModels) {
        if (target === search) {
          query = "";
          search?.blur();
        }
        return;
      }
      if (query || target === search) {
        clear();
        search?.blur();
      }
      return;
    }
    // The rest act on the releases. Arrow keys, Home and End scroll the models.
    if (
      lib.showingModels &&
      !["region", "palette", "settings", "shortcuts", "search", "refresh", "refreshAll"].includes(action)
    )
      return;
    event.preventDefault();
    switch (action) {
      case "region":
        return cycle(event.shiftKey);
      case "palette":
        lib.modal = "palette";
        return;
      case "settings":
        return lib.openSettings();
      case "shortcuts":
        return lib.openSettings("shortcuts");
      case "search":
        search?.focus();
        search?.select();
        return;
      case "refresh":
        return lib.showingModels
          ? lib.refreshModels(true)
          : lib.refresh(lib.filter);
      case "refreshAll":
        return lib.refresh(all);
      case "mark":
        return lib.confirm();
      case "find":
      case "findNext":
        reader?.findText(action === "find", event.shiftKey);
        return;
    }
    if (!feed.current) return;
    if (action === "Home" || action === "End") {
      const row = feed.rows[action === "Home" ? 0 : feed.rows.length - 1];
      feed.select(row.id);
      return list?.focusRow(row.id);
    }
    if (action === "next" || action === "previous") {
      const selectedId = feed.current.id;
      const index = feed.rows.indexOf(feed.current);
      if (
        index === feed.rows.length - 1 &&
        action === "next" &&
        feed.page?.next
      )
        await feed.load(lib.filter, true);
      if (feed.selected !== selectedId) return;
      const row =
        feed.rows[index + (action === "next" ? 1 : -1)] ?? feed.current;
      if (!row) return;
      feed.select(row.id);
      await tick();
      await list?.focusRow(row.id);
    } else if (action === "toggle") await lib.toggle(feed.current);
    else if (action === "open") {
      const item = target instanceof Element ? target.closest(".item") : null;
      const id = item?.id.slice(4) ?? feed.current.id;
      const release = await request(commands.getRelease(id));
      const source = lib.sources.get(release.release.source_id);
      lib.openNoteLink(
        release.release.url || source?.official_web_url || "",
        release.official,
      );
    }
  }
</script>

<svelte:window
  onkeydown={(event) => keyboard(event).catch(lib.report)}
  onfocus={focus}
  onblur={focus}
  onresize={resized}
  onclick={links}
  onauxclick={links}
/>
<svelte:document onvisibilitychange={focus} />
<header data-tauri-drag-region>
  <Snow />
  <Layers class="brand" size={23} /><strong>Diffwire</strong>
  {#if !lib.needsOnboarding}
    <div class="search">
      <Search /><input
        bind:this={search}
        maxlength="256"
        aria-label="Search releases"
        placeholder="Search releases…"
        value={query}
        oninput={(event) => {
          query = event.currentTarget.value;
          applySearch(query);
        }}
      />
      {#if query}<button aria-label="Clear search" onclick={clear}>
          <X />
        </button>{/if}
      <button aria-label="Commands" onclick={() => (lib.modal = "palette")}>
        <kbd>Ctrl K</kbd>
      </button>
    </div>
    {#if checks.shown}
      <small class="ml-auto" title={"Last checked " + exact(checks.checked)}>
        {checks.text}
      </small>
      <button
        class="outline"
        title={checks.hint}
        onclick={checks.refresh}
        disabled={checks.busy}
      >
        <RefreshCw class={checks.busy ? "spin" : ""} /> Refresh
      </button>
    {/if}
  {/if}
  <div
    class="controls"
    class:ml-auto={lib.needsOnboarding || !checks.shown}
  >
    <button
      title="Minimize"
      aria-label="Minimize"
      onclick={() => app.minimize()}
    >
      <Minus />
    </button><button
      title={maximized ? "Restore" : "Maximize"}
      aria-label={maximized ? "Restore" : "Maximize"}
      onclick={() => app.toggleMaximize()}
    >
      {#if maximized}<Copy size={13} />{:else}<Square size={13} />{/if}
    </button><button
      title="Close"
      aria-label="Close"
      onclick={() => app.close()}
    >
      <X />
    </button>
  </div>
</header>
{#if lib.needsOnboarding}
  <div class="onboarding-shell">
    <SourceLibrary
      mode="onboarding"
      onAdvanced={(prefillUrl) => lib.manage(newSource(prefillUrl))}
    />
  </div>
{:else}
  <main
    bind:this={mainEl}
    style:--feed-width={effectiveFeedWidth !== null
      ? effectiveFeedWidth + "px"
      : undefined}
  >
    <Sidebar {light} />
    {#if lib.showingModels}{#key lib.modelPage}<Models />{/key}{:else}
      <FeedList bind:this={list} />
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="splitter"
        role="separator"
        tabindex="0"
        aria-orientation="vertical"
        aria-label="Resize feed list"
        aria-valuemin={bounds.min}
        aria-valuemax={bounds.max}
        aria-valuenow={ariaFeedWidth}
        data-dragging={dragging}
        onpointerdown={startDrag}
        onpointermove={moveDrag}
        onpointerup={endDrag}
        onpointercancel={endDrag}
        onlostpointercapture={endDrag}
        ondblclick={resetDivider}
        onkeydown={dividerKey}
      ></div>
      {#if feed.current && source}
        {#key feed.current.id}<Reader
            bind:this={reader}
            row={feed.current}
            {source}
          />{/key}
      {:else if feed.loading}<article aria-busy="true">
          <div class="skeleton"></div>
        </article>
      {:else}<div class="empty">
          <Layers size={32} />Select a release to read
        </div>{/if}
    {/if}
  </main>
  <StatusBar />
  <Palette {light} />
{/if}
<Settings />
<Dialog.Root
  open={!!lib.pendingLink}
  onOpenChange={(open) => {
    if (!open) lib.pendingLink = null;
  }}
>
  <Dialog.Portal>
    <Dialog.Overlay class="shade" />
    <Dialog.Content class="dialog confirm">
      {#if lib.pendingLink}
        {@const target = lib.pendingLink}
        <Dialog.Title>Open external link?</Dialog.Title>
        <Dialog.Description>
          {#if target.reason === "mismatch"}
            This link’s text mentions <strong>{target.shownDomain}</strong>,
            but it opens <strong>{target.domain}</strong>.
          {:else}
            This note is from a Custom source and opens
            <strong>{target.domain}</strong>.
          {/if}
        </Dialog.Description>
        <code class="link-preview">{target.href}</code>
        <div class="line">
          <Dialog.Close class="ml-auto">Cancel</Dialog.Close>
          <button
            class="active"
            onclick={() => {
              const url = target.href;
              lib.pendingLink = null;
              lib.open(url);
            }}
          >
            Open {target.domain}
          </button>
        </div>
      {/if}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>
