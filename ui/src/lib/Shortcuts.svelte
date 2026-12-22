<script lang="ts">
  import { Dialog } from "bits-ui";
  import { library as lib } from "./state.svelte";
  import type { SingleKeys } from "./bindings";

  let prefs = $derived(lib.prefs?.settings);
  let singleDisabled = $derived(prefs?.single_keys === "disabled");

  type ShortcutRow = {
    keys: string[];
    description: string;
    single?: boolean;
  };

  const shortcuts: ShortcutRow[] = [
    { keys: ["Ctrl+K"], description: "Open command palette" },
    { keys: ["/"], description: "Focus release search", single: true },
    { keys: ["?"], description: "Open keyboard shortcuts", single: true },
    { keys: ["F6", "Shift+F6"], description: "Cycle regions forward / back" },
    {
      keys: ["Tab", "Shift+Tab"],
      description: "Next / previous control within region or dialog",
    },
    {
      keys: ["Up", "Down", "Home", "End"],
      description: "Move within tree, list, menu or results",
    },
    {
      keys: ["Left", "Right"],
      description: "Collapse or parent / expand or first child",
    },
    {
      keys: ["Enter", "Space"],
      description: "Activate / toggle focused control",
    },
    {
      keys: ["J", "K"],
      description: "Open next / previous release",
      single: true,
    },
    {
      keys: ["R", "Shift+R"],
      description: "Refresh current scope / all followed sources",
      single: true,
    },
    {
      keys: ["M", "Shift+M"],
      description: "Toggle read / confirm Mark all as read in scope",
      single: true,
    },
    { keys: ["F5", "Ctrl+R"], description: "Refresh current scope" },
    { keys: ["O"], description: "Open official release page", single: true },
    {
      keys: ["Ctrl+F", "F3", "Shift+F3"],
      description: "Find in reader / next / previous match",
    },
    { keys: ["Page Up", "Page Down"], description: "Scroll focused pane" },
    {
      keys: ["Shift+F10"],
      description: "Context menu including Refresh now",
    },
    { keys: ["Ctrl+,"], description: "Open settings" },
    {
      keys: ["Alt+Up", "Alt+Down"],
      description: "Reorder focused catalogue item in Settings",
    },
    {
      keys: ["Esc"],
      description: "Close top overlay or clear search and restore focus",
    },
    { keys: ["Alt+Space", "Alt+F4"], description: "Window menu / close" },
  ];
</script>

{#if prefs}
  <label>
    <span>
      Single-key shortcuts
      <small class="setting-hint">
        Suppressed while editing or composing text
      </small>
    </span>
    <select
      value={prefs.single_keys}
      onchange={(event) =>
        lib.save({
          single_keys: event.currentTarget.value as SingleKeys,
        })}
    >
      <option value="enabled">Enabled</option>
      <option value="disabled">Disabled</option>
    </select>
  </label>
{/if}
<div class="shortcuts" role="list" aria-label="Keyboard shortcuts">
  {#each shortcuts as item}
    <div
      class="shortcut-row"
      class:muted={item.single && singleDisabled}
      role="listitem"
    >
      <span>{item.description}</span>
      <span class="keys">
        {#each item.keys as key}
          <kbd>{key}</kbd>
        {/each}
      </span>
    </div>
  {/each}
</div>
<hr />
<div class="line">
  <small>Press <kbd>?</kbd> anytime to open this list.</small>
  <Dialog.Close class="active ml-auto">Done</Dialog.Close>
</div>
