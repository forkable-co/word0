// Recently-used font families, remembered across sessions (client-side only —
// a small UX nicety, like WordCraft's recent fonts). Stored in localStorage;
// the most-recent first, capped, deduped case-sensitively on the family name.

const KEY = "word0.recentFonts";
const MAX = 8;

/** The remembered recent families, most-recent first. Never throws (a blocked or
 *  corrupt localStorage just yields an empty list). */
export function getRecentFonts(): string[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((f): f is string => typeof f === "string").slice(0, MAX) : [];
  } catch {
    return [];
  }
}

/** Record `family` as the most-recently used, moving it to the front. Returns the
 *  updated list so a caller can update state without a re-read. */
export function addRecentFont(family: string): string[] {
  const name = family.trim();
  if (!name) return getRecentFonts();
  const next = [name, ...getRecentFonts().filter((f) => f !== name)].slice(0, MAX);
  try {
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    /* storage unavailable (private mode, quota) — recents just won't persist */
  }
  return next;
}
