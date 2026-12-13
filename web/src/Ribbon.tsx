// The WordCraft-style command ribbon. A fixed tab strip (File + the WordCraft
// tabs); the Home tab is a live formatting toolbar (FormatBar) and the other tabs
// render their curated group/button layout (ribbonLayout.ts, translated from
// WordCraft's ribbon source). Buttons run engine commands; dialog/window commands
// that aren't on the HTTP surface yet render disabled.

import { useState } from "react";
import type { FormatState } from "./api";
import { Icon } from "./Icon";
import { iconForCommand } from "./icons";
import { RIBBON_LAYOUT, isUnavailable, type RibbonItemDef } from "./ribbonLayout";

const TAB_NAMES = ["Home", ...RIBBON_LAYOUT.map((t) => t.name)];

export function Ribbon({
  onCommand,
  onOpenBackstage,
  onOpenFind,
  format,
  busy,
}: {
  /** Run an engine command by id. */
  onCommand: (id: string, params?: unknown) => void;
  /** Open the File backstage (the File tab is not a ribbon panel). */
  onOpenBackstage: () => void;
  /** Open the find/replace bar (Home › Editing). */
  onOpenFind: (mode: "find" | "replace") => void;
  /** Active formatting at the caret, for the Home toolbar's live state. */
  format?: FormatState;
  busy: boolean;
}) {
  const [activeTab, setActiveTab] = useState("Home");
  const current = TAB_NAMES.includes(activeTab) ? activeTab : "Home";
  const curated = RIBBON_LAYOUT.find((t) => t.name === current);

  return (
    <div className="ribbon">
      <nav className="ribbon-tabs" role="tablist" aria-label="Ribbon tabs">
        <button className="ribbon-file" onClick={onOpenBackstage} title="File">
          File
        </button>
        {TAB_NAMES.map((name) => (
          <button
            key={name}
            role="tab"
            aria-selected={name === current}
            className={name === current ? "on" : ""}
            onClick={() => setActiveTab(name)}
          >
            {name}
          </button>
        ))}
      </nav>

      {current === "Home" ? (
        <FormatBar format={format} busy={busy} onCommand={onCommand} onOpenFind={onOpenFind} />
      ) : curated ? (
        <div className="ribbon-groups" role="tabpanel" aria-label={`${current} commands`}>
          {curated.groups.map((g) => (
            <div className="ribbon-group" key={g.name}>
              <div className="ribbon-buttons">
                {g.items.map((item) => (
                  <RibbonButtonView key={item.command + item.label} item={item} busy={busy} onCommand={onCommand} />
                ))}
              </div>
              <div className="ribbon-group-name">{g.name}</div>
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function RibbonButtonView({
  item,
  busy,
  onCommand,
}: {
  item: RibbonItemDef;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
}) {
  const unavailable = isUnavailable(item.command);
  const ic = item.icon ?? iconForCommand(item.command) ?? undefined;
  return (
    <button
      className={`ribbon-btn${item.big ? " has-icon rb-big" : " rb-small"}`}
      title={unavailable ? `${item.label} — not available yet` : item.label}
      disabled={busy || unavailable}
      onClick={() => onCommand(item.command)}
    >
      {ic && <Icon name={ic} className="rb-icon" />}
      {item.big && <span className="rb-label">{item.label}</span>}
    </button>
  );
}

// A Word-style Home tab: real Font and Paragraph controls with live active state
// (bold/italic/underline/strike reflect the caret's formatting) instead of the
// generic catalog buttons. Everything still runs engine commands.
const FB_FONTS = [
  "Aptos",
  "Calibri",
  "Arial",
  "Times New Roman",
  "Georgia",
  "Cambria",
  "Verdana",
  "Courier New",
];
const FB_SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];

const FB_STYLES = ["Normal", "Heading 1", "Heading 2", "Title"];

function FormatBar({
  format,
  busy,
  onCommand,
  onOpenFind,
}: {
  format?: FormatState;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
  onOpenFind: (mode: "find" | "replace") => void;
}) {
  const f = format ?? {};
  const font = typeof f.font === "string" ? f.font : "";
  const size = typeof f.size === "number" ? f.size : null;
  const styleName = typeof f.styleName === "string" ? f.styleName : "";

  const face = (id: string, glyph: string, style?: React.CSSProperties) => {
    const ic = iconForCommand(id);
    return ic ? <Icon name={ic} /> : <span style={style}>{glyph}</span>;
  };

  const toggle = (on: boolean | undefined, id: string, label: string, glyph: string, style?: React.CSSProperties) => (
    <button
      className={`fb-btn fb-toggle${on ? " active" : ""}`}
      title={label}
      aria-label={label}
      aria-pressed={!!on}
      disabled={busy}
      onClick={() => onCommand(id)}
    >
      {face(id, glyph, style)}
    </button>
  );

  const action = (id: string, label: string, glyph: string) => (
    <button
      className="fb-btn"
      title={label}
      aria-label={label}
      disabled={busy}
      onClick={() => onCommand(id)}
    >
      {face(id, glyph)}
    </button>
  );

  const big = (id: string, label: string) => (
    <button
      className="ribbon-btn has-icon"
      title={label}
      disabled={busy}
      onClick={() => onCommand(id)}
    >
      <Icon name={iconForCommand(id) ?? "paste"} className="rb-icon" />
      <span className="rb-label">{label}</span>
    </button>
  );

  return (
    <div className="ribbon-groups formatbar" role="tabpanel" aria-label="Home commands">
      <div className="ribbon-group">
        {big("edit.paste", "Paste")}
        <div className="ribbon-group-name">Clipboard</div>
      </div>
      <div className="ribbon-group">
        <div className="fb-rows">
          <div className="fb-row">
            {action("edit.cut", "Cut", "✂")}
            {action("edit.copy", "Copy", "⧉")}
            {action("edit.formatPainter", "Format Painter", "🖌")}
          </div>
        </div>
        <div className="ribbon-group-name">&nbsp;</div>
      </div>
      <div className="ribbon-group">
        <div className="fb-rows">
          <div className="fb-row">
            <select
              className="fb-select fb-font"
              title="Font"
              value={FB_FONTS.includes(font) ? font : ""}
              disabled={busy}
              onChange={(e) => e.target.value && onCommand("format.font", { name: e.target.value })}
            >
              <option value="" disabled>
                {font || "Font"}
              </option>
              {FB_FONTS.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
            <select
              className="fb-select fb-size"
              title="Font size"
              value={size !== null && FB_SIZES.includes(size) ? String(size) : ""}
              disabled={busy}
              onChange={(e) => e.target.value && onCommand("format.size", { size: Number(e.target.value) })}
            >
              <option value="" disabled>
                {size ?? "—"}
              </option>
              {FB_SIZES.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
            {action("format.growFont", "Grow font", "A▴")}
            {action("format.shrinkFont", "Shrink font", "A▾")}
          </div>
          <div className="fb-row">
            {toggle(f.bold, "format.bold", "Bold (Ctrl/Cmd+B)", "B", { fontWeight: 700 })}
            {toggle(f.italic, "format.italic", "Italic (Ctrl/Cmd+I)", "I", { fontStyle: "italic" })}
            {toggle(f.underline, "format.underline", "Underline (Ctrl/Cmd+U)", "U", {
              textDecoration: "underline",
            })}
            {toggle(f.strike, "format.strikethrough", "Strikethrough", "S", {
              textDecoration: "line-through",
            })}
          </div>
        </div>
        <div className="ribbon-group-name">Font</div>
      </div>

      <div className="ribbon-group">
        <div className="fb-rows">
          <div className="fb-row">
            {action("para.bullets", "Bullets", "•")}
            {action("para.numbering", "Numbering", "1.")}
          </div>
          <div className="fb-row">
            {action("para.alignLeft", "Align left", "⬅")}
            {action("para.alignCenter", "Center", "⬌")}
            {action("para.alignRight", "Align right", "➡")}
            {action("para.justify", "Justify", "☰")}
          </div>
        </div>
        <div className="ribbon-group-name">Paragraph</div>
      </div>

      <div className="ribbon-group">
        <div className="fb-styles">
          {FB_STYLES.map((s) => (
            <button
              key={s}
              className={`fb-style${styleName === s ? " active" : ""}`}
              title={s}
              disabled={busy}
              onClick={() => onCommand("styles.apply", { style: s })}
            >
              {s}
            </button>
          ))}
        </div>
        <div className="ribbon-group-name">Styles</div>
      </div>

      <div className="ribbon-group">
        <div className="fb-rows">
          <div className="fb-row">
            <button className="fb-btn" title="Find (Ctrl/Cmd+F)" disabled={busy} onClick={() => onOpenFind("find")}>
              <Icon name="find" />
            </button>
            <button className="fb-btn" title="Replace (Ctrl/Cmd+H)" disabled={busy} onClick={() => onOpenFind("replace")}>
              <Icon name="replace" />
            </button>
            {action("select.all", "Select all", "▣")}
          </div>
        </div>
        <div className="ribbon-group-name">Editing</div>
      </div>
    </div>
  );
}
