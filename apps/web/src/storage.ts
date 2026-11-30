// `localStorage` access that never throws, and `sessionStorage` for what one tab remembers
// across a reload. Storage can be missing or blocked (private windows, site data turned off);
// callers then keep their values in memory for this page only.

type Area = "local" | "session";

function store(area: Area = "local"): Storage | undefined {
  try {
    return (area === "local" ? globalThis.localStorage : globalThis.sessionStorage) ?? undefined;
  } catch {
    return undefined;
  }
}

export function readItem(key: string, area: Area = "local"): string | null {
  try {
    return store(area)?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

/** Writes `value`; returns `false` when the browser refused, so the caller knows it will not persist. */
export function writeItem(key: string, value: string, area: Area = "local"): boolean {
  try {
    const storage = store(area);
    if (!storage) return false;
    storage.setItem(key, value);
    return true;
  } catch {
    return false;
  }
}

export function removeItem(key: string, area: Area = "local"): void {
  try {
    store(area)?.removeItem(key);
  } catch {
    // Nothing stored, nothing to remove.
  }
}
