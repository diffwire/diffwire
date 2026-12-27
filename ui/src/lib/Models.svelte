<script lang="ts">
  import { tick } from "svelte";
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import Bell from "@lucide/svelte/icons/bell";
  import Radar from "@lucide/svelte/icons/radar";
  import Check from "@lucide/svelte/icons/check";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { Select, Tooltip } from "bits-ui";
  import { library as lib } from "./state.svelte";
  import { tile } from "./ModelParts.svelte";
  import ModelChanges from "./ModelChanges.svelte";
  import ModelRow from "./ModelRow.svelte";
  import ModelStory from "./ModelStory.svelte";
  import ModelTimeline from "./ModelTimeline.svelte";
  import ModelWatch from "./ModelWatch.svelte";
  import {
    byMonth,
    identity,
    inView,
    listedLabs,
    longDay,
    rhythm,
    type Model,
    type View,
  } from "./models";
  import type { ListCheck_Serialize as ListCheck } from "./bindings";

  let on = $derived(lib.prefs?.settings.track_models === "on");
  let tracker = $derived(lib.tracker);
  let index = $derived(lib.modelIndex);
  let views = $derived<Partial<Record<View, string>>>({
    all: "All",
    rumoured: "Rumoured",
    released: "Released",
    ...(index.watches.size ? { watching: "Watching" } : {}),
  });
  let picked = $state<View>("all");
  // The last watch may have gone while the view was open.
  let view = $derived(picked in views ? picked : "all");
  /** An empty value would mean that nothing is chosen. */
  const everyLab = "*";
  let chosen = $state("");
  let labs = $derived(tracker ? listedLabs(tracker) : []);
  // The chosen lab may have left the list since.
  let lab = $derived(labs.some(({ id }) => id === chosen) ? chosen : "");
  let labOptions = $derived([
    { value: everyLab, label: "All labs" },
    ...labs.map(({ id, name }) => ({ value: id, label: name })),
  ]);
  let filter = $derived(inView(index, view, lab));
  let rumours = $derived((tracker?.rumours ?? []).filter(filter));
  let released = $derived((tracker?.released ?? []).filter(filter));
  let months = $derived(byMonth(released));
  let changes = $derived(index.unseen.filter(filter));
  let changesOpen = $state(false);
  /** An empty list says why, unless the filters are the reason. */
  let filtered = $derived(!!lab || view === "watching");
  const settled = (check?: ListCheck) => !!check?.updated && !check.error;
  let showRumours = $derived(
    view !== "released" &&
      (rumours.length > 0 || !filtered || !settled(tracker?.rumour_check)),
  );
  let showReleased = $derived(
    view !== "rumoured" &&
      (released.length > 0 || !filtered || !settled(tracker?.released_check)),
  );

  type Story = { at: string; rumour?: string };
  let story = $state<Story>();
  /** Where each open story was opened from. */
  let trail = $state<{ story?: Story; top: number; focus: string }[]>([]);
  let scroller = $state<HTMLElement>();
  const find = (item?: Story) =>
    item && (index.models.get(item.at) ?? index.rumours.get(item.rumour ?? ""));
  // A rumour keeps its story when it is released, even under another name.
  let model = $derived(find(story));
  let previous = $derived(find(trail.at(-1)?.story));

  $effect(() => {
    // The model has left both lists.
    if (story && tracker && !model) showList();
  });
  async function show(top: number, focus: string) {
    await tick();
    if (scroller) scroller.scrollTop = top;
    const target =
      document.getElementById(focus) ??
      document.querySelector<HTMLElement>('#models-back,.views [aria-pressed="true"]');
    target?.focus({ preventScroll: true });
  }
  function open(next: Model, origin: string) {
    trail.push({ story, top: scroller?.scrollTop ?? 0, focus: origin });
    story = {
      at: identity(next),
      rumour: "id" in next ? next.id : next.stories[0]?.id,
    };
    show(0, "models-back");
    const at = story.at;
    lib
      .seeChanges(index.unseen.filter((change) => identity(change) === at))
      .catch(lib.report);
  }
  function back() {
    const from = trail.pop();
    story = from?.story;
    show(from?.top ?? 0, from?.focus ?? "");
  }
  function showList(of = chosen) {
    chosen = of;
    story = undefined;
    trail = [];
    show(0, "");
  }
  function keydown(event: KeyboardEvent) {
    const wanted =
      (event.key === "Escape" && !event.altKey) ||
      (event.key === "ArrowLeft" && event.altKey);
    if (
      !wanted ||
      !model ||
      event.defaultPrevented ||
      event.ctrlKey ||
      event.shiftKey ||
      event.isComposing ||
      lib.modal ||
      lib.pendingLink ||
      (event.target instanceof Element && event.target.closest("input")) ||
      document.querySelector('[role="menu"],[role="listbox"]')
    )
      return;
    event.preventDefault();
    back();
  }
</script>

<svelte:window onkeydown={keydown} />

{#snippet missing(check: ListCheck | undefined, list: string, none: string)}
  {#if check?.updated}{none}
  {:else if check?.error}Couldn’t get {list}: {check.error}. Diffwire will try
    again.
  {:else}Getting {list}…{/if}
{/snippet}
{#snippet outdated(check: ListCheck | undefined, list: string)}
  {#if check?.updated && check.error}
    <p class="notice-text" role="status">
      Couldn’t update {list}: {check.error}. Showing the list from
      {longDay(check.updated)}.
    </p>
  {/if}
{/snippet}

<section class="models" aria-label="Models">
  <div class="bar">
    {#if on && model}
      <button id="models-back" title="Back (Esc or Alt+Left)" onclick={back}>
        <ArrowLeft /> Back to {previous?.name ?? "models"}
      </button>
    {:else}
      <strong class="truncate" class:mr-auto={!on}>Models</strong>
      {#if on}
        <div class="views mr-auto" role="group" aria-label="Show">
          {#each Object.entries(views) as [key, label] (key)}
            <button
              class:active={view === key}
              aria-pressed={view === key}
              onclick={() => (picked = key as View)}
            >
              {#if key === "watching"}<Bell size={14} />{/if}{label}
            </button>
          {/each}
        </div>
        <Select.Root
          type="single"
          items={labOptions}
          value={lab || everyLab}
          onValueChange={(value) => (chosen = value === everyLab ? "" : value)}
        >
          <Select.Trigger
            class="outline select"
            aria-label={"Lab: " + (lib.labNames.get(lab) ?? "All labs")}
          >
            {lib.labNames.get(lab) ?? "All labs"}<ChevronDown />
          </Select.Trigger>
          <Select.Portal>
            <Select.Content class="popup options" align="end" sideOffset={6}>
              {#each labOptions as { value, label } (value)}
                <Select.Item {value} {label}>
                  {#snippet children({ selected })}
                    {label}{#if selected}<Check />{/if}
                  {/snippet}
                </Select.Item>
              {/each}
            </Select.Content>
          </Select.Portal>
        </Select.Root>
      {/if}
    {/if}
  </div>
  {#if !lib.prefs}
    <div class="scroll" aria-busy="true"></div>
  {:else if !on}
    <div class="empty models-intro">
      <Radar size={32} />
      <strong>Track AI models</strong>
      <p>
        See which models have been released, and which are rumoured, with the
        evidence behind each rumour.
      </p>
      <p>
        Diffwire will download two lists while it runs: released models from
        models.dev, and rumours from Diffwire’s GitHub repository. Neither is
        official.
      </p>
      <button class="active" onclick={() => lib.save({ track_models: "on" })}>
        Turn on model tracking
      </button>
    </div>
  {:else}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div
      bind:this={scroller}
      class="scroll"
      tabindex="0"
      role="region"
      aria-label={model ? "Model story" : "Model list"}
    >
      <Tooltip.Provider delayDuration={300} disableCloseOnTriggerClick>
        <div class="models-page">
          {#if model}
            <ModelStory {model} {open} showLab={(id) => { picked = "all"; showList(id); }} />
          {:else}
            {#if lab}
              <div class="model-line lab-line">
                {@render tile(lab)}
                <strong>{lib.labNames.get(lab)}</strong>
                <span class="muted">{rhythm(tracker?.rhythms[lab], lib.today)}</span>
                <ModelWatch {lab} />
              </div>
            {/if}
            <ModelChanges
              {changes}
              all={changes.length === index.unseen.length}
              {open}
              bind:expanded={changesOpen}
            />
            <ModelTimeline {released} {rumours} {open} />
            {#if showRumours}
              <h2>Rumoured</h2>
              {@render outdated(tracker?.rumour_check, "the rumours")}
              <ul class="rumours">
                {#each rumours as rumour (rumour.id)}
                  <ModelRow model={rumour} {open} />
                {:else}
                  <li class="models-none">
                    {@render missing(
                      tracker?.rumour_check,
                      "the rumours",
                      "No rumours right now.",
                    )}
                  </li>
                {/each}
              </ul>
            {/if}
            {#if showReleased}
              <h2>Released</h2>
              {@render outdated(tracker?.released_check, "the released models")}
              {#each months as { label, models } (label)}
                <h3 class="month">{label}</h3>
                <ul class="released">
                  {#each models as item (identity(item))}
                    <ModelRow model={item} {open} />
                  {/each}
                </ul>
              {:else}
                <p class="models-none">
                  {@render missing(
                    tracker?.released_check,
                    "the released models",
                    "No models in the last 12 months.",
                  )}
                </p>
              {/each}
              <p class="models-source">
                Released in the last 12 months, according to
                <a href="https://models.dev" title="https://models.dev"
                  >models.dev</a
                >, a community list.
              </p>
            {/if}
            {#if !showRumours && !showReleased}
              <div class="models-none">
                <p>
                  {view === "watching"
                    ? "Nothing you watch is listed here."
                    : "Nothing from this lab here."}
                </p>
                <button class="outline" onclick={() => { picked = "all"; showList(""); }}>
                  Show all models
                </button>
              </div>
            {/if}
          {/if}
        </div>
      </Tooltip.Provider>
    </div>
  {/if}
</section>
