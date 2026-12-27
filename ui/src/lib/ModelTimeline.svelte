<script module lang="ts">
  const KEY = "diffwire.model-timeline";
</script>

<script lang="ts">
  import CalendarClock from "@lucide/svelte/icons/calendar-clock";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import ChevronRight from "@lucide/svelte/icons/chevron-right";
  import ChevronUp from "@lucide/svelte/icons/chevron-up";
  import { DropdownMenu as Menu } from "bits-ui";
  import { library as lib } from "./state.svelte";
  import { modelName, tile } from "./ModelParts.svelte";
  import {
    plural,
    releaseDays,
    shortDay,
    type OpenStory,
    type RatedRumour,
    type ReleasedModel,
  } from "./models";

  let { released, rumours, open }: {
    released: ReleasedModel[]; rumours: RatedRumour[]; open: OpenStory;
  } = $props();

  function load() {
    try {
      return localStorage.getItem(KEY) !== "closed";
    } catch {
      return true;
    }
  }
  let expanded = $state(load());
  let more = $state(false);
  function toggle() {
    expanded = !expanded;
    try {
      localStorage.setItem(KEY, expanded ? "open" : "closed");
    } catch {
      /* The choice then lasts until the page closes. */
    }
  }

  let days = $derived(releaseDays(released, lib.today));
  let total = $derived(days.reduce((sum, day) => sum + day.releases.length, 0));
  /** Only what somebody said. It has no place on the calendar. */
  let stated = $derived(rumours.filter((model) => model.expected));
  let label = $derived(total ? "Release timeline" : "Stated timing");
  let opening = false;
</script>

{#if total || stated.length}
  <section class="timeline" aria-label={label}>
    <button class="timeline-toggle" aria-expanded={expanded} onclick={toggle}>
      {#if expanded}<ChevronDown size={15} />{:else}<ChevronRight size={15} />{/if}
      <strong>{label}</strong>
      <small>
        {total ? `${plural(total, "release")} in the last 4 weeks` : plural(stated.length, "model")}
      </small>
    </button>
    {#if expanded && total}
      <div class="axis" role="group" aria-label="Release dates">
        {#each days as { date, releases }, i (date)}
          {@const last = i === days.length - 1}
          {@const week = i % 7 === 0}
          {@const id = "day-" + date}
          {@const title = `${shortDay(date)}: ${releases.map((model) => model.name).join(", ")}`}
          <div class="day" class:week>
            {#if releases.length > 1}
              <Menu.Root onOpenChange={(value) => { if (value) opening = false; }}>
                <Menu.Trigger {id} class="pin" {title} aria-label={title}>
                  <span class="total">{releases.length}</span>
                </Menu.Trigger>
                <Menu.Portal>
                  <Menu.Content
                    class="popup"
                    sideOffset={4}
                    onCloseAutoFocus={(event) => { if (opening) event.preventDefault(); }}
                  >
                    {#each releases as model (model.lab + model.key)}
                      <Menu.Item
                        class="release-option"
                        onSelect={() => {
                          opening = true;
                          open(model, id);
                        }}
                      >
                        {@render tile(model.lab)}{model.name}
                      </Menu.Item>
                    {/each}
                  </Menu.Content>
                </Menu.Portal>
              </Menu.Root>
            {:else if releases.length}
              <button {id} class="pin" {title} aria-label={title} onclick={() => open(releases[0], id)}>
                <span class="single"></span>
              </button>
            {:else if last}<span class="today"></span>{/if}
            {#if week || last}
              <span class="axis-label" aria-hidden="true">{last ? "Today" : shortDay(date)}</span>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    {#if expanded && stated.length}
      <div class="stated" role="group" aria-label="Stated timing">
        <CalendarClock size={14} />
        <ul>
          {#each more ? stated : stated.slice(0, 1) as model (model.id)}
            <li>
              {@render modelName(model, open, "timing")}
              <span>{model.expected!.text} · {model.expected!.who}</span>
            </li>
          {/each}
        </ul>
        {#if stated.length > 1}
          <button class="model-action" aria-expanded={more} onclick={() => (more = !more)}>
            {#if more}Show less <ChevronUp size={14} />
            {:else}{stated.length - 1} more <ChevronDown size={14} />{/if}
          </button>
        {/if}
      </div>
    {/if}
  </section>
{/if}
