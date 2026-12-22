export const FEED_WIDTH_KEY = "diffwire:feed-width";
export const MIN_FEED_WIDTH = 240;
export const MAX_FEED_WIDTH = 600;
export const MIN_READER_WIDTH = 360;
export const DIVIDER_WIDTH = 1;
export const STEP_SMALL = 16;
export const STEP_LARGE = 48;

export function feedWidthBounds(mainWidth: number, sidebarWidth: number) {
  const available = Math.floor(
    mainWidth - sidebarWidth - DIVIDER_WIDTH - MIN_READER_WIDTH,
  );
  const max = Math.max(MIN_FEED_WIDTH, Math.min(MAX_FEED_WIDTH, available));
  return { min: MIN_FEED_WIDTH, max };
}

export function clampFeedWidth(
  width: number,
  mainWidth: number,
  sidebarWidth: number,
) {
  const { min, max } = feedWidthBounds(mainWidth, sidebarWidth);
  return Math.round(Math.min(max, Math.max(min, width)));
}

export function stepFeedWidth(
  key: string,
  current: number,
  mainWidth: number,
  sidebarWidth: number,
  shift = false,
): number | null {
  const { min, max } = feedWidthBounds(mainWidth, sidebarWidth);
  const step = shift ? STEP_LARGE : STEP_SMALL;
  switch (key) {
    case "ArrowLeft":
      return clampFeedWidth(current - step, mainWidth, sidebarWidth);
    case "ArrowRight":
      return clampFeedWidth(current + step, mainWidth, sidebarWidth);
    case "Home":
      return min;
    case "End":
      return max;
    default:
      return null;
  }
}

export function loadFeedWidth(
  storage: Pick<Storage, "getItem"> = localStorage,
) {
  try {
    const raw = storage.getItem(FEED_WIDTH_KEY);
    if (raw === null) return null;
    const value = Number(raw);
    return Number.isFinite(value) && value > 0 ? Math.round(value) : null;
  } catch {
    return null;
  }
}

export function saveFeedWidth(
  width: number | null,
  storage: Pick<Storage, "setItem" | "removeItem"> = localStorage,
) {
  try {
    if (width === null) storage.removeItem(FEED_WIDTH_KEY);
    else storage.setItem(FEED_WIDTH_KEY, String(Math.round(width)));
  } catch {
    /* Ignore storage quota or privacy-mode errors for layout preference. */
  }
}
