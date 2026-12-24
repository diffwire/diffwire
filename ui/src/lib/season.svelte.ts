// Festive snow in the title bar. The date decides whether it exists at all, so it
// puts itself away after Christmas and comes back in December without a release.
const KEY = "diffwire.snow";

/** 1 December to 6 January, in local time. */
export function festive(date: Date) {
  return (
    date.getMonth() === 11 || (date.getMonth() === 0 && date.getDate() <= 6)
  );
}

function load() {
  try {
    return localStorage.getItem(KEY) !== "off";
  } catch {
    return true;
  }
}

// With animations off no flake would show, so offer nothing.
function still() {
  return globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
}

class Snow {
  season = $state(festive(new Date()) && !still());
  on = $state(load());

  check(date = new Date()) {
    this.season = festive(date) && !still();
  }

  toggle() {
    this.on = !this.on;
    try {
      localStorage.setItem(KEY, this.on ? "on" : "off");
    } catch {
      /* The choice then lasts until the app closes. */
    }
  }
}

export const snow = new Snow();
