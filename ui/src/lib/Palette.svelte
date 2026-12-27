<script lang="ts">
  import { Dialog } from "bits-ui";
  import Search from "@lucide/svelte/icons/search";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import CheckCheck from "@lucide/svelte/icons/check-check";
  import Sun from "@lucide/svelte/icons/sun";
  import Plus from "@lucide/svelte/icons/plus";
  import SlidersHorizontal from "@lucide/svelte/icons/sliders-horizontal";
  import Folder from "@lucide/svelte/icons/folder";
  import FileText from "@lucide/svelte/icons/file-text";
  import Layers from "@lucide/svelte/icons/layers";
  import CircleArrowUp from "@lucide/svelte/icons/circle-arrow-up";
  import Keyboard from "@lucide/svelte/icons/keyboard";
  import Radar from "@lucide/svelte/icons/radar";
  import { all, library as lib, request } from "./state.svelte";
  import {
    commands,
    type FeedSnapshot_Serialize as Snapshot,
  } from "./bindings";
  import { matches, moveResult, paletteViewName } from "./actions";
  import { updates } from "./updates.svelte";
  import { tick } from "svelte";
  let { light }: { light: boolean } = $props();
  let query = $state("");
  let index = $state(0);
  let page = $state<Snapshot>();
  let origin: HTMLElement | null;
  let results: HTMLDivElement;
  type Item = {
    group: string;
    label: string;
    icon: typeof Search;
    hint?: string;
    run: () => void;
  };
  let view = $derived(
    lib.showingModels ? "models" : paletteViewName(lib.title, lib.filter),
  );
  let items = $derived.by(() => {
    const entries: Item[] = [
      {
        group: "Actions",
        label: "Refresh all sources",
        hint: "Shift R",
        icon: RefreshCw,
        run: () => lib.refresh(all),
      },
      ...(lib.showingModels && lib.prefs?.settings.track_models !== "on"
        ? []
        : [
            {
              group: "Actions",
              label: "Refresh " + view,
              hint: "R",
              icon: RefreshCw,
              run: () =>
                lib.showingModels
                  ? lib.refreshModels(true)
                  : lib.refresh(lib.filter),
            },
          ]),
      ...(lib.showingModels
        ? []
        : [
            {
              group: "Actions",
              label: "Mark all in " + view + " as read",
              hint: "Shift M",
              icon: CheckCheck,
              run: () => lib.confirm().catch(lib.report),
            },
          ]),
      {
        group: "Actions",
        label: "Open models",
        icon: Radar,
        run: () => lib.openModels(),
      },
      {
        group: "Actions",
        label: "Toggle theme",
        icon: Sun,
        run: () => lib.save({ theme: light ? "dark" : "light" }),
      },
      {
        group: "Actions",
        label: "Add source",
        icon: Plus,
        run: () => lib.openLibrary(),
      },
      {
        group: "Actions",
        label: "Open settings",
        hint: "Ctrl ,",
        icon: SlidersHorizontal,
        run: () => lib.openSettings(),
      },
      {
        group: "Actions",
        label: "Keyboard shortcuts",
        hint: "?",
        icon: Keyboard,
        run: () => lib.openSettings("shortcuts"),
      },
      {
        group: "Actions",
        label: "Check for app updates",
        icon: CircleArrowUp,
        run: () => {
          lib.openSettings();
          updates.check();
        },
      },
      ...lib.catalog.categories.map((category) => ({
        group: "Categories",
        icon: Folder,
        label: category.label,
        run: () => lib.show({ ...all, category_id: category.id }),
      })),
      ...lib.catalog.sources.map((source) => ({
        group: "Sources",
        icon: Layers,
        label: source.name,
        run: () => lib.show({ ...all, source_id: source.id }),
      })),
    ];
    const filtered = entries.filter((item) => matches(item.label, query));
    const snapshot = page;
    if (snapshot?.bound.filter.search === query.trim()) {
      const tidy = lib.prefs?.settings.tidy_notes !== "off";
      for (const row of snapshot.rows.slice(0, 10)) {
        filtered.push({
          group: "Releases · all sources",
          label: tidy ? row.display_title : row.title,
          hint: lib.sources.get(row.source_id)?.name,
          icon: FileText,
          run: () => {
            lib.selectResult(snapshot, row.id);
          },
        });
      }
    }
    return filtered;
  });
  $effect(() => {
    if (lib.modal !== "palette") return;
    origin =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    query = "";
    index = 0;
    page = undefined;
  });
  $effect(() => {
    const value = query.trim();
    if (!value || lib.modal !== "palette") return;
    let current = true;
    const timer = setTimeout(
      () =>
        request(commands.feed({ ...all, search: value }, null))
          .then((data) => {
            if (current) page = data;
          })
          .catch(lib.report),
      180,
    );
    return () => {
      current = false;
      clearTimeout(timer);
    };
  });
  async function execute(item: Item) {
    lib.modal = null;
    await tick();
    item.run();
  }
  async function keyboard(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === "Enter") {
      event.preventDefault();
      if (items[index]) await execute(items[index]);
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    index = moveResult(event.key, index, items.length);
    await tick();
    document
      .getElementById("command-" + index)
      ?.scrollIntoView({ block: "nearest" });
  }
</script>

<Dialog.Root
  open={lib.modal === "palette"}
  onOpenChange={(open) => {
    if (!open && lib.modal === "palette") lib.modal = null;
  }}
>
  <Dialog.Portal>
    <Dialog.Overlay class="shade" />
    <Dialog.Content
      class="dialog palette"
      onCloseAutoFocus={(event) => {
        event.preventDefault();
        origin?.focus();
      }}
    >
      <Dialog.Title class="sr-only">Commands</Dialog.Title>
      <div class="line">
        <Search /><input
          role="combobox"
          maxlength="256"
          aria-expanded="true"
          aria-label="Commands"
          aria-controls="commands"
          aria-activedescendant={items.length ? "command-" + index : undefined}
          placeholder="Search releases, jump to a source or run a command…"
          bind:value={query}
          oninput={() => {
            index = 0;
            results.scrollTop = 0;
          }}
          onkeydown={keyboard}
        /><kbd>Esc</kbd>
      </div>
      <div
        role="listbox"
        aria-label="Results"
        id="commands"
        bind:this={results}
      >
        {#each items as item, position}
          {#if items[position - 1]?.group !== item.group}<h3>
              {item.group}
            </h3>{/if}
          <button
            role="option"
            aria-selected={position === index}
            class:active={position === index}
            id={"command-" + position}
            tabindex="-1"
            onclick={() => execute(item)}
          >
            <item.icon /><span class="truncate">{item.label}</span>
            {#if item.hint && (item.group !== "Actions" || lib.prefs?.settings.single_keys !== "disabled" || item.hint.startsWith("Ctrl"))}<kbd
                class="ml-auto"
              >
                {item.hint}
              </kbd>{/if}
          </button>
        {:else}<p>No results</p>{/each}
      </div>
      <Dialog.Description class="palette-footer">
        <span><kbd>↑</kbd><kbd>↓</kbd> Navigate</span>
        <span><kbd>↵ Enter</kbd> Select</span>
        <span><kbd>Esc</kbd> Close</span>
      </Dialog.Description>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>
