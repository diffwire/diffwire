<script lang="ts">
  import Inbox from "@lucide/svelte/icons/inbox";
  import Mail from "@lucide/svelte/icons/mail";
  import Folder from "@lucide/svelte/icons/folder";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import Sun from "@lucide/svelte/icons/sun";
  import Moon from "@lucide/svelte/icons/moon";
  import SlidersHorizontal from "@lucide/svelte/icons/sliders-horizontal";
  import Layers from "@lucide/svelte/icons/layers";
  import Radar from "@lucide/svelte/icons/radar";
  import Ellipsis from "@lucide/svelte/icons/ellipsis";
  import Snowflake from "@lucide/svelte/icons/snowflake";
  import { SvelteSet } from "svelte/reactivity";
  import { DropdownMenu as Menu } from "bits-ui";
  import Product from "./Product.svelte";
  import UpdateNotice from "./UpdateNotice.svelte";
  import { snow } from "./season.svelte";
  import { all, library as lib, type Scope } from "./state.svelte";
  import { exact, statusLabel, trustLabel } from "./format";
  import { save, type RecordItem } from "./catalog";
  function context(event: MouseEvent | KeyboardEvent) {
    const button = (event.target as Element)
      .closest(".nav")
      ?.querySelector<HTMLButtonElement>(".more");
    if (button) {
      event.preventDefault();
      button.focus();
      button.click();
    }
  }
  function navigate(event: KeyboardEvent) {
    if (event.shiftKey && event.key === "F10") return context(event);
    if (
      ![
        "ArrowUp",
        "ArrowDown",
        "Home",
        "End",
        "ArrowLeft",
        "ArrowRight",
      ].includes(event.key)
    )
      return;
    const row = (event.target as HTMLElement).closest(".nav");
    if (!row) return;
    event.preventDefault();
    const buttons = Array.from(
      document.querySelectorAll<HTMLElement>("nav button.nav,nav .choice"),
    );
    const index = buttons.findIndex((button) => row.contains(button));
    const disclosure = row.querySelector<HTMLButtonElement>(".disclosure");
    switch (event.key) {
      case "ArrowRight":
        if (disclosure?.ariaExpanded === "false") disclosure.click();
        else if (disclosure) buttons[index + 1]?.focus();
        break;
      case "ArrowLeft":
        if (disclosure?.ariaExpanded === "true") disclosure.click();
        else
          row
            .closest(".children")
            ?.previousElementSibling?.querySelector<HTMLElement>(".choice")
            ?.focus();
        break;
      case "Home":
        buttons[0]?.focus();
        break;
      case "End":
        buttons.at(-1)?.focus();
        break;
      default:
        buttons[index + (event.key === "ArrowDown" ? 1 : -1)]?.focus();
    }
  }

  const collapsed = new SvelteSet<string>();
  let { light }: { light: boolean } = $props();
  let prefs = $derived(lib.prefs?.settings);
  /** What the feed is limited to, while the feed is what is shown. */
  let filter = $derived(lib.showingModels ? undefined : lib.filter);
</script>

{#snippet count(value?: number, description = "unread")}
  {#if value}<small
      class="count"
      aria-label={value + " " + description}
      title={String(value)}
    >
      {value > 99 ? "99+" : value}
    </small>{/if}
{/snippet}
{#snippet refresh(scope: Scope, name: string, item: RecordItem)}
  <button
    class="quick"
    title={"Refresh " + name}
    aria-label={"Refresh " + name}
    onclick={() => lib.refresh(scope)}
  >
    <RefreshCw size={14} />
  </button>
  <Menu.Root>
    <Menu.Trigger class="quick more" aria-label={"Menu for " + name}>
      <Ellipsis />
    </Menu.Trigger>
    <Menu.Portal>
      <Menu.Content class="popup" side="right" align="start" sideOffset={6}>
        <Menu.Item onSelect={() => lib.refresh(scope)}>Refresh now</Menu.Item>
        <Menu.Item onSelect={() => lib.confirm(scope).catch(lib.report)}>
          Mark all as read
        </Menu.Item>
        <Menu.Item onSelect={() => lib.manage(item)}>Edit</Menu.Item>
        <Menu.Item
          onSelect={() =>
            lib
              .change(save({ ...item, followed: !item.followed }))
              .catch(lib.report)}
        >
          {item.followed ? "Unfollow" : "Follow"}
        </Menu.Item>
      </Menu.Content>
    </Menu.Portal>
  </Menu.Root>
{/snippet}
{#snippet tree(parent: string | null, depth: number)}
  {#each lib.usedCategories.filter((category) => category.parent === parent) as category (category.id)}
    {@const children = lib.usedCategories.some(
      (child) => child.parent === category.id,
    )}
    {@const scope = { ...all, category_id: category.id }}
    <div
      class="nav"
      class:active={filter?.category_id === category.id}
      style:padding-left={depth * 18 + "px"}
    >
      {#if children}
        <button
          class="disclosure"
          aria-label={"Expand " + category.label}
          aria-expanded={!collapsed.has(category.id)}
          onclick={() =>
            collapsed.has(category.id)
              ? collapsed.delete(category.id)
              : collapsed.add(category.id)}
        >
          {#if collapsed.has(category.id)}<ChevronRight />{:else}<ChevronDown
            />{/if}
        </button>
      {/if}
      <button
        class="choice"
        aria-current={filter?.category_id === category.id}
        onkeydown={navigate}
        onclick={() => lib.show(scope)}
      >
        {#if !children}<Folder />{/if}<span class="truncate">
          {category.label}
        </span>{@render count(lib.counts.by_category[category.id])}
      </button>
      {@render refresh(scope, category.label, category)}
    </div>
    {#if children && !collapsed.has(category.id)}<div class="children">
        {@render tree(category.id, depth + 1)}
      </div>{/if}
  {/each}
{/snippet}
<aside>
  <nav oncontextmenu={context} aria-label="Releases and models">
    {#each [false, true] as unread}
      {@const active =
        !!filter &&
        !filter.source_id &&
        !filter.category_id &&
        filter.unread_only === unread}
      <button
        class="nav"
        class:active
        aria-current={active}
        onkeydown={navigate}
        onclick={() => lib.show({ ...all, unread_only: unread })}
      >
        {#if unread}<Mail /> Unread releases{:else}<Inbox /> All releases{/if}{@render count(
          lib.counts.total_unread,
        )}
      </button>
    {/each}
    <h2>Tracker</h2>
    <button
      class="nav"
      class:active={lib.showingModels}
      aria-current={lib.showingModels}
      onkeydown={navigate}
      onclick={() => lib.openModels()}
    >
      <Radar /> Models
      {#if prefs?.track_models === "on"}
        {@render count(lib.modelIndex.dots.size, "models with unseen changes")}
      {/if}
    </button>
    {#if lib.usedCategories.length}
      <h2>Categories</h2>
      {@render tree(null, 0)}
    {/if}
    <h2>Sources</h2>
    {#each lib.catalog.sources.filter((source) => source.followed) as source (source.id)}
      {@const sync = lib.health.sources.find(
        (state) => state.source_id === source.id,
      )}
      {@const scope = { ...all, source_id: source.id }}
      {@const info = [
        source.name,
        sync && statusLabel(sync.last_status),
        sync?.last_error,
        "Last checked " + exact(sync?.last_checked_at),
        "Last success " + exact(sync?.last_success_at),
      ]
        .filter(Boolean)
        .join("\n")}
      <div class="nav" class:active={filter?.source_id === source.id}>
        <button
          class="choice"
          aria-current={filter?.source_id === source.id}
          onkeydown={navigate}
          title={info}
          aria-label={info +
            " · " +
            trustLabel(source) +
            " · " +
            (lib.counts.by_source[source.id] ?? 0) +
            " unread"}
          onclick={() => lib.show(scope)}
        >
          <Product {source} />
          {#if lib.progress.checking.includes(source.id)}<RefreshCw
              class="spin"
              size={13}
            />{:else if sync?.last_error}<span class="error-dot"></span>{/if}
          {@render count(lib.counts.by_source[source.id])}
        </button>
        {@render refresh(scope, source.name, source)}
      </div>
    {/each}
  </nav>
  <UpdateNotice />
  {#if prefs}
    {#if snow.season}
      <button class="nav" onclick={() => snow.toggle()}>
        <Snowflake />{snow.on ? "Stop the snow" : "Let it snow"}
      </button>
    {/if}
    <button
      class="nav"
      onclick={() =>
        lib.save({ theme: light ? "dark" : "light" })}
    >
      {#if light}<Moon /> Dark theme{:else}<Sun /> Light theme{/if}
    </button>
    <button class="nav" onclick={() => lib.manage()}>
      <Layers />Manage sources
    </button>
    <button class="nav" onclick={() => lib.openSettings()}>
      <SlidersHorizontal />Settings
    </button>
  {/if}
</aside>
