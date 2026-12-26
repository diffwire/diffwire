<script lang="ts">
  import { Dialog } from "bits-ui";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import Plus from "@lucide/svelte/icons/plus";
  import Folder from "@lucide/svelte/icons/folder";
  import Trash2 from "@lucide/svelte/icons/trash-2";
  import {
    commands,
    type Preview_Serialize as Preview,
    type CatalogFormat,
    type Category_Serialize as Category,
  } from "./bindings";
  import { library as lib, request, errorMessage } from "./state.svelte";
  import {
    ancestors,
    isSource,
    newSource,
    save,
    label,
    type RecordItem,
  } from "./catalog";
  import ImportPreview from "./ImportPreview.svelte";
  import Product from "./Product.svelte";
  import Editor from "./Editor.svelte";
  import SourceLibrary from "./SourceLibrary.svelte";
  let removing = $state<RecordItem>();
  let busy = $state(false);
  let message = $state("");
  let error = $state("");
  let preview = $state<Preview | null>(null);
  let format = $state<CatalogFormat>("Toml");
  async function perform(operation: () => Promise<void>) {
    if (busy) return;
    busy = true;
    message = error = "";
    try {
      await operation();
    } catch (reason) {
      error = errorMessage(reason, String(reason));
    } finally {
      busy = false;
    }
  }
  function move(category: Category, direction: number) {
    const categories = lib.catalog.categories;
    const siblings = categories.filter(
      (item) => item.parent === category.parent,
    );
    const neighbor = siblings[siblings.indexOf(category) + direction];
    if (!neighbor) return;
    const ids = categories.map((item) =>
      item === neighbor
        ? category.id
        : item === category
          ? neighbor.id
          : item.id,
    );
    perform(() => lib.change({ kind: "Order", ids }));
  }
  function edit(item: RecordItem) {
    error = message = "";
    lib.editor = item;
  }
  function remove(item: RecordItem) {
    perform(async () => {
      await lib.change({
        kind: isSource(item) ? "RemoveSource" : "RemoveCategory",
        id: item.id,
      });
      removing = undefined;
    });
  }
</script>

{#if lib.editor}
  <Editor item={lib.editor} close={() => (lib.editor = undefined)} />
{:else if lib.browsingLibrary}
  <SourceLibrary
    mode="add"
    onClose={() => (lib.browsingLibrary = false)}
    onAdvanced={(prefillUrl) => {
      lib.browsingLibrary = false;
      const base = newSource();
      edit(
        prefillUrl
          ? { ...base, url: prefillUrl, official_web_url: prefillUrl }
          : base,
      );
    }}
  />
{:else if preview}
  {@const catalog = preview.catalog}
  <ImportPreview
    {preview}
    {busy}
    waiting={busy && lib.waiting}
    cancel={() => {
      preview = null;
      error = "";
    }}
    apply={(mode) =>
      perform(async () => {
        await lib.change({ kind: "Import", catalog, mode });
        preview = null;
        message = "Catalog imported.";
      })}
  />
{:else}
  {#snippet controls(item: RecordItem)}
    <button
      class="ml-auto"
      aria-pressed={item.followed}
      aria-label={"Follow " + label(item)}
      disabled={busy}
      onclick={() =>
        perform(() => lib.change(save({ ...item, followed: !item.followed })))}
    >
      {item.followed ? "✓ Following" : "Follow"}
    </button>
    <button aria-label={"Edit " + label(item)} onclick={() => edit(item)}>
      Edit
    </button>
    <button
      aria-label={"Remove " + label(item)}
      onclick={() => {
        error = "";
        removing = item;
      }}
    >
      <Trash2 size={14} />
    </button>
  {/snippet}
  {#snippet tree(parent: string | null)}
    {@const siblings = lib.catalog.categories.filter(
      (category) => category.parent === parent,
    )}
    {#each siblings as category, index (category.id)}
      <div
        class="line"
        style:padding-left={ancestors(category, lib.categories).length * 18 +
          "px"}
      >
        <button
          aria-label={"Move " + category.label + " up"}
          disabled={busy || !index}
          onclick={() => move(category, -1)}
        >
          <ChevronUp />
        </button>
        <button
          aria-label={"Move " + category.label + " down"}
          disabled={busy || index === siblings.length - 1}
          onclick={() => move(category, 1)}
        >
          <ChevronDown />
        </button>
        <Folder /><button
          class="truncate"
          onkeydown={(event) => {
            if (event.altKey && ["ArrowDown", "ArrowUp"].includes(event.key)) {
              event.preventDefault();
              move(category, event.key === "ArrowDown" ? 1 : -1);
            }
          }}
          onclick={() => edit(category)}
        >
          {category.label}
        </button>
        {@render controls(category)}
      </div>
      {@render tree(category.id)}
    {/each}
  {/snippet}
  <div class="line">
    <strong>Categories</strong><button
      class="outline ml-auto"
      onclick={() =>
        edit({
          id: crypto.randomUUID(),
          label: "",
          parent: null,
          followed: true,
          sort_order: (lib.catalog.categories.at(-1)?.sort_order ?? 0) + 1,
        })}
    >
      <Plus />Add category
    </button>
  </div>
  <div class="records">{@render tree(null)}</div>
  <hr />
  <div class="line">
    <strong>Sources</strong><small>
      {lib.catalog.sources.filter((item) => item.followed).length} followed
    </small><button
      class="outline ml-auto"
      onclick={() => {
        error = message = "";
        lib.browsingLibrary = true;
      }}
    >
      <Plus />Add source
    </button>
  </div>
  <div class="records">
    {#each lib.catalog.sources as source (source.id)}
      <div class="line">
        <Product {source} /><small class="truncate">
          {source.categories
            .map((id) => lib.categories.get(id)?.label)
            .join(" · ")}
        </small>{@render controls(source)}
      </div>
    {/each}
  </div>
  <hr />
  <div class="line">
    <button
      disabled={busy}
      class="outline"
      onclick={() =>
        perform(async () => {
          try {
            preview = await request(commands.chooseCatalog());
          } catch (reason) {
            throw new Error(
              "Import preview · Invalid file. Nothing changed. " +
                errorMessage(reason, ""),
            );
          }
        })}
    >
      Import…
    </button>
    <select aria-label="Export format" bind:value={format}>
      <option value="Toml">TOML</option><option value="Json">JSON</option>
    </select>
    <button
      disabled={busy}
      class="outline"
      onclick={() =>
        perform(async () => {
          if (await request(commands.exportCatalog(format))) {
            message = "Catalog exported.";
            lib.notify("Catalog exported");
          }
        })}
    >
      Export…
    </button>
    <small role="status">
      {lib.waiting ? "Saving after the current check…" : message}
    </small>
    <Dialog.Close class="active ml-auto" disabled={!!lib.saving}>
      Done
    </Dialog.Close>
  </div>
  <Dialog.Root
    bind:open={
      () => !!removing,
      (open) => {
        if (!open && !busy) removing = undefined;
      }
    }
  >
    <Dialog.Portal>
      <Dialog.Overlay class="shade" /><Dialog.Content class="dialog confirm">
        {#if removing}
          {@const item = removing}
          <Dialog.Title>Remove {label(item)}?</Dialog.Title>
          <Dialog.Description>
            {#if isSource(item)}This permanently deletes this source’s saved
              releases and read history. Unfollow instead to keep them.{:else}This
              removes the tag from {lib.catalog.sources.filter((source) =>
                source.categories.includes(item.id),
              ).length} sources. Children become top-level categories. Sources and
              saved releases stay intact.{/if}
          </Dialog.Description>
          <div class="line">
            {#if busy && lib.waiting}<small role="status">
                Saving after the current check…
              </small>{/if}
            <Dialog.Close class="ml-auto" disabled={busy}>Cancel</Dialog.Close><button
              disabled={busy}
              class="text-destructive"
              onclick={() => remove(item)}
            >
              Remove
            </button>
          </div>
          {#if error}<small role="alert">{error}</small>{/if}
        {/if}
      </Dialog.Content>
    </Dialog.Portal>
  </Dialog.Root>
{/if}
{#if error && !removing}<p role="alert">{error}</p>{/if}
