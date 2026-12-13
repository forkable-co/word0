/// <reference types="vite/client" />
// WordCraft's icon set, vendored under ./icons/*.svg (see icons/ATTRIBUTION.md).
// The SVGs draw with `currentColor`, so they theme with the surrounding text
// colour. Vite inlines them as raw strings at build time via a glob import, so a
// lookup is synchronous and there is no network request per icon.

const raw = import.meta.glob<string>("./icons/*.svg", {
  query: "?raw",
  import: "default",
  eager: true,
});

// Map "bold" -> the file's raw SVG markup, keyed by base name.
const byName: Record<string, string> = {};
for (const [path, svg] of Object.entries(raw)) {
  const name = path.replace(/^.*\/([^/]+)\.svg$/, "$1");
  byName[name] = svg;
}

/** A few command ids whose last segment doesn't match an icon file name. */
const COMMAND_ICON_OVERRIDES: Record<string, string> = {
  "format.strikethrough": "strike",
  "format.doubleStrikethrough": "strike",
  "format.growFont": "grow",
  "format.shrinkFont": "shrink",
  "format.color": "fontColor",
  "para.alignLeft": "alignLeft",
  "para.alignCenter": "alignCenter",
  "para.alignRight": "alignRight",
  "para.justify": "justify",
  "para.bullets": "bullets",
  "para.numbering": "numbering",
  "edit.undo": "undo",
  "edit.redo": "redo",
  "edit.find": "find",
  "edit.replace": "replace",
  "edit.cut": "cut",
  "edit.copy": "copy",
  "edit.paste": "paste",
};

/** True if an icon with this exact file name exists. */
export function hasIcon(name: string): boolean {
  return name in byName;
}

/** The raw SVG markup for a name, or null. */
export function iconSvg(name: string): string | null {
  return byName[name] ?? null;
}

/** The best icon name for a command id: an override, else its last segment if
 *  that names an icon, else null (caller falls back to a text label). */
export function iconForCommand(commandId: string): string | null {
  const override = COMMAND_ICON_OVERRIDES[commandId];
  if (override && byName[override]) return override;
  const seg = commandId.split(".").pop() ?? commandId;
  return byName[seg] ? seg : null;
}
