export function keyAction(event: KeyboardEvent, enabled: boolean) {
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.metaKey ||
    event.altKey
  )
    return;
  const key = event.key.toLowerCase();
  if (event.ctrlKey) {
    if (!event.shiftKey) {
      if (key === "k") return "palette";
      if (key === ",") return "settings";
      if (key === "f") return "find";
    }
    return;
  }
  if (event.key === "Escape") return "escape";
  if (event.key === "F6") return "region";
  if (event.key === "F3") return "findNext";
  const target = event.target;
  if (
    target instanceof HTMLElement &&
    (target.isContentEditable ||
      target.closest("input,select,textarea,[role=menu],[role=listbox],[aria-haspopup=listbox],[role=separator]"))
  )
    return;
  if (event.key === "?") return enabled ? "shortcuts" : undefined;
  if (event.shiftKey)
    return enabled
      ? key === "r"
        ? "refreshAll"
        : key === "m"
          ? "mark"
          : undefined
      : undefined;
  if (event.key === "Home" || event.key === "End") return event.key;
  if (!enabled && key.length === 1) return;
  // Enter and Space stay with the focused control's native activation behavior.
  switch (key) {
    case "r":
      return "refresh";
    case "/":
      return "search";
    case "j":
    case "arrowdown":
      return "next";
    case "k":
    case "arrowup":
      return "previous";
    case "m":
      return "toggle";
    case "o":
      return "open";
  }
}

/** WebView2 reloads the page on these, which would lose the open view. */
export function reloadKey(event: KeyboardEvent) {
  return (
    event.key === "F5" ||
    (event.ctrlKey && !event.altKey && event.key.toLowerCase() === "r")
  );
}

export function escapePattern(value: string) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function debounce(run: (value: string) => void) {
  let timer: ReturnType<typeof setTimeout>;
  return (value: string) => {
    clearTimeout(timer);
    if (!value) run("");
    else timer = setTimeout(() => run(value), 180);
  };
}

export function moveResult(key: string, index: number, length: number) {
  if (!length) return 0;
  switch (key) {
    case "ArrowDown":
      return (index + 1) % length;
    case "ArrowUp":
      return (index + length - 1) % length;
    case "Home":
      return 0;
    case "End":
      return length - 1;
    default:
      return index;
  }
}
export function matches(label: string, query: string) {
  return query
    .toLowerCase()
    .trim()
    .split(/\s+/)
    .every((term) => label.toLowerCase().includes(term));
}

export function paletteViewName(
  title: string,
  filter: {
    source_id: string | null;
    category_id: string | null;
    unread_only: boolean;
  },
) {
  if (!filter.source_id && !filter.category_id)
    return filter.unread_only ? "unread releases" : "all releases";
  return title;
}
