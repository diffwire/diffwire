<script lang="ts">
  import { untrack, tick } from "svelte";
  import { library as lib, RequestError, errorMessage } from "./state.svelte";
  import { save, ancestors, isSource, type RecordItem } from "./catalog";
  import SourceFields from "./SourceFields.svelte";
  let { item, close }: { item: RecordItem; close: () => void } = $props();
  let draft = $state(untrack(() => $state.snapshot(item)));
  let sourceFields = $state<SourceFields>();
  let busy = $state(false);
  let error = $state("");
  let field = $state<string | null>(null);
  let form: HTMLFormElement;
  let existing = $derived(
    isSource(draft) ? lib.sources.has(draft.id) : lib.categories.has(draft.id),
  );
  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    busy = true;
    error = "";
    try {
      const record = isSource(draft) ? sourceFields!.value() : draft;
      await lib.change(save(record));
      close();
    } catch (reason) {
      field = reason instanceof RequestError ? reason.field : null;
      error = errorMessage(reason, "Could not save changes.");
      await tick();
      if (reason instanceof RequestError && reason.field) {
        const target = form.elements.namedItem(reason.field);
        if (target instanceof HTMLInputElement) {
          const details = target.closest("details");
          if (details) details.open = true;
          target.focus();
        }
      }
    } finally {
      busy = false;
    }
  }
</script>

<form
  bind:this={form}
  onsubmit={submit}
  oninput={() => {
    error = "";
    field = null;
  }}
>
  <strong>
    {existing ? "Edit" : "Add"}
    {isSource(draft) ? "source" : "category"}
  </strong>
  {#if isSource(draft)}
    <SourceFields source={draft} {field} {error} bind:this={sourceFields} />
  {:else}
    {@const id = draft.id}
    <label>
      Name<input required pattern=".*\S.*" bind:value={draft.label} />
    </label>
    <label>
      Parent<select bind:value={draft.parent}>
        <option value={null}>Top level</option>
        {#each lib.catalog.categories.filter((category) => category.id !== id && !ancestors(category, lib.categories).includes(id)) as category}<option
            value={category.id}
          >
            {category.label}
          </option>{/each}
      </select>
    </label>
    <label>
      Order<input
        required
        type="number"
        min="-2147483648"
        max="2147483647"
        bind:value={draft.sort_order}
      />
    </label>
    <label>
      Following<input type="checkbox" bind:checked={draft.followed} />
    </label>
  {/if}
  {#if error && !field}<p role="alert">{error}</p>{/if}
  <hr />
  <div class="line">
    {#if busy && lib.waiting}<small role="status">
        Saving after the current check…
      </small>{/if}
    <button type="button" class="ml-auto" disabled={busy} onclick={close}>
      Cancel
    </button><button class="active" disabled={busy}>Save</button>
  </div>
</form>
