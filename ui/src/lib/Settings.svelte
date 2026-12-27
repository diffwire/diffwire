<script lang="ts">
  import { Dialog } from "bits-ui";
  import X from "@lucide/svelte/icons/x";
  import { library as lib } from "./state.svelte";
  import Catalog from "./Catalog.svelte";
  import AppUpdates from "./AppUpdates.svelte";
  import Shortcuts from "./Shortcuts.svelte";
  import type { Settings_Serialize as Settings } from "./bindings";
  let prefs = $derived(lib.prefs?.settings);
  const tabs = [
    ["general", "General"],
    ["catalog", "Sources & categories"],
    ["shortcuts", "Keyboard shortcuts"],
  ] as const;
  type GeneralKey = Exclude<keyof Settings, "single_keys">;
  const choices = {
    poll_interval_minutes: {
      label: "Poll while running",
      hint: "GitHub sources may update less often, to stay within GitHub's limit",
      options: {
        off: "Off",
        5: "5 min",
        15: "15 min",
        30: "30 min",
        60: "60 min",
      },
    },
    mark_read_mode: {
      label: "Mark as read",
      options: {
        dwell_1500ms: "After 1.5 seconds",
        immediate: "Immediately",
        manual: "Manually",
      },
    },
    theme: {
      label: "Theme",
      options: { dark: "Dark", light: "Light", system: "System" },
    },
    show_prereleases: {
      label: "Show pre-release builds",
      hint: "Beta, nightly, preview and release candidates",
      options: { off: "Off", on: "On" },
    },
    update_checks: {
      label: "Check for updates automatically",
      options: { automatic: "On", manual: "Off" },
    },
    tidy_notes: {
      label: "Tidy release notes",
      options: { on: "On", off: "Off" },
    },
    track_models: {
      label: "Track AI models",
      hint: "Downloads lists from models.dev and Diffwire’s GitHub repository",
      options: { off: "Off", on: "On" },
    },
    model_notifications: {
      label: "Windows notifications for models and labs you watch",
      hint: "One notification per check, unless you’re looking at Models",
      options: { off: "Off", on: "On" },
    },
  } satisfies {
    [Key in GeneralKey]: {
      label: string;
      hint?: string;
      options: Record<Settings[Key], string>;
    };
  };
  let origin: HTMLElement | null;
  $effect(() => {
    if (lib.modal === "settings")
      origin =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
  });
</script>

<Dialog.Root
  bind:open={
    () => lib.modal === "settings",
    (open) => {
      if (!open && lib.modal === "settings" && !lib.saving) {
        lib.modal = null;
        lib.editor = undefined;
        lib.browsingLibrary = false;
      }
    }
  }
>
  <Dialog.Portal>
    <Dialog.Overlay class="shade" /><Dialog.Content
      class="dialog settings"
      onCloseAutoFocus={(event) => {
        event.preventDefault();
        origin?.focus();
      }}
    >
      <div class="line">
        <Dialog.Title class="mr-auto">Settings</Dialog.Title>
        {#each tabs as [tab, label]}
          <button
            disabled={!!lib.editor || lib.browsingLibrary}
            class:active={lib.tab === tab}
            aria-pressed={lib.tab === tab}
            onclick={() => (lib.tab = tab)}
          >
            {label}
          </button>
        {/each}
        <Dialog.Close aria-label="Close settings" disabled={!!lib.saving}>
          <X />
        </Dialog.Close>
      </div>
      <Dialog.Description class="sr-only">
        Manage preferences and the release catalog
      </Dialog.Description>
      <hr />
      {#if lib.tab === "general" && prefs}
        {#each Object.keys(choices) as field}
          {@const key = field as GeneralKey}
          {@const item = choices[key]}
          {#if key === "tidy_notes"}
            <hr />
            <h3 class="reading-heading">Reading</h3>
          {:else if key === "track_models"}
            <hr />
            <h3 class="reading-heading">Models</h3>
          {/if}
          <label>
            <span>
              {item.label}
              {#if "hint" in item && item.hint}<small class="setting-hint">
                  {item.hint}
                </small>{/if}
            </span>
            <select
              disabled={key === "model_notifications" && prefs.track_models !== "on"}
              value={prefs[key]}
              onchange={(event) =>
                lib.save({ [key]: event.currentTarget.value })}
            >
              {#each Object.entries(item.options) as [value, label]}<option
                  {value}
                >
                  {label}
                </option>{/each}
            </select>
          </label>
        {/each}
        <hr />
        <AppUpdates />
        <hr />
        <div class="line">
          <small>Preferences are saved automatically.</small><Dialog.Close
            class="active ml-auto"
          >
            Done
          </Dialog.Close>
        </div>
      {:else if lib.tab === "shortcuts"}
        <Shortcuts />
      {:else}
        <Catalog />
      {/if}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>
