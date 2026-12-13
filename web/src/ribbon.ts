// Turn the engine's flat command catalog into a Word-style ribbon.
//
// Each command carries a `location` path like `"Home › Font › Underline"`.
// The ribbon is two levels deep: the first segment is the TAB (Home, Insert,
// Layout…), the second is the GROUP box within that tab (Font, Paragraph…).
// Deeper segments are kept as an optional sub-label on the button so nothing
// from the engine is silently dropped. Commands whose location has no group
// segment fall into a group named after the tab itself.
//
// This is pure data transformation (no React), so the grouping is easy to
// reason about and the component stays about rendering.

import type { EngineCommand } from "./api";

const SEP = "›";

/** Word's natural tab order; tabs the engine adds beyond this list follow in
 *  first-appearance order. `File` is intentionally last — its commands aren't
 *  document edits this UI drives. */
const TAB_ORDER = [
  "Home",
  "Insert",
  "Draw",
  "Design",
  "Layout",
  "References",
  "Citations",
  "Mailings",
  "Review",
  "View",
  "Header & Footer",
  "Equation",
  "Chart Design",
  "Editing",
  "Agents",
  "File",
];

export type RibbonButton = {
  cmd: EngineCommand;
  /** Deeper location segments beyond tab/group, e.g. `"Underline"`; else "". */
  sub: string;
  /** True when the command takes no parameters (`params` is `"{}"`), so it can
   *  run on a single click without a parameter prompt. */
  parameterless: boolean;
};

export type RibbonGroup = { name: string; buttons: RibbonButton[] };
export type RibbonTab = { name: string; groups: RibbonGroup[] };

/** Split a `A › B › C` path into trimmed segments. */
export function splitLocation(location: string): string[] {
  return location
    .split(SEP)
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
}

function tabRank(name: string): number {
  const i = TAB_ORDER.indexOf(name);
  return i === -1 ? TAB_ORDER.length : i;
}

/** Build the ordered tab → group → button tree from the catalog. Tabs and
 *  groups keep a stable order; within a group, buttons keep catalog order. */
export function buildRibbon(commands: EngineCommand[]): RibbonTab[] {
  const tabs = new Map<string, Map<string, RibbonButton[]>>();
  // First-seen order, so unknown tabs/groups stay deterministic.
  const tabSeen: string[] = [];

  for (const cmd of commands) {
    const parts = splitLocation(cmd.location);
    if (parts.length === 0) continue;
    const tab = parts[0];
    const group = parts[1] ?? parts[0];
    const sub = parts.slice(2).join(` ${SEP} `);

    if (!tabs.has(tab)) {
      tabs.set(tab, new Map());
      tabSeen.push(tab);
    }
    const groups = tabs.get(tab)!;
    if (!groups.has(group)) groups.set(group, []);
    groups.get(group)!.push({
      cmd,
      sub,
      parameterless: cmd.params.trim() === "{}",
    });
  }

  return tabSeen
    .map((name) => ({
      name,
      groups: [...tabs.get(name)!.entries()].map(([gname, buttons]) => ({
        name: gname,
        buttons,
      })),
    }))
    .sort((a, b) => {
      const r = tabRank(a.name) - tabRank(b.name);
      return r !== 0 ? r : tabSeen.indexOf(a.name) - tabSeen.indexOf(b.name);
    });
}
