// The WordCraft-style command ribbon, built from the engine's live catalog.
//
// Tabs run across the top (Home, Insert, Layout…); the active tab shows its
// groups as labelled boxes of command buttons. A parameterless command runs on
// a single click. A command that takes parameters arms a small editor strip
// below the ribbon (prefilled with the engine's own parameter hint) so the edit
// is honest about what it needs rather than guessing values.
//
// Every run goes through the caller's `onRun`, which drives the live session —
// so a format applies to whatever the session's current selection/caret is.

import { useMemo, useState } from "react";
import type { EngineCommand, FormatState } from "./api";
import { buildRibbon, type RibbonButton } from "./ribbon";
import { Icon } from "./Icon";
import { iconForCommand } from "./icons";

export function Ribbon({
  commands,
  onRun,
  onCommand,
  onOpenBackstage,
  format,
  busy,
}: {
  commands: EngineCommand[];
  onRun: (cmd: EngineCommand, params: unknown) => void | Promise<void>;
  /** Run an engine command by id (used by the Home formatting toolbar). */
  onCommand: (id: string, params?: unknown) => void;
  /** Open the File backstage (the File tab is not a ribbon panel). */
  onOpenBackstage: () => void;
  /** Active formatting at the caret, for the toolbar's live state. */
  format?: FormatState;
  busy: boolean;
}) {
  // The File tab opens the backstage, not a ribbon panel, and its file.* commands
  // aren't available over HTTP — so drop it from the generated tabs.
  const tabs = useMemo(() => buildRibbon(commands).filter((t) => t.name !== "File"), [commands]);
  const [activeTab, setActiveTab] = useState<string | null>(null);
  const [armed, setArmed] = useState<EngineCommand | null>(null);

  if (tabs.length === 0) return null;
  const current = tabs.find((t) => t.name === activeTab) ?? tabs[0];

  function click(b: RibbonButton) {
    if (b.parameterless) {
      void onRun(b.cmd, {});
    } else {
      // Toggle the param editor for this command.
      setArmed((a) => (a?.id === b.cmd.id ? null : b.cmd));
    }
  }

  return (
    <div className="ribbon">
      <nav className="ribbon-tabs" role="tablist" aria-label="Ribbon tabs">
        <button className="ribbon-file" onClick={onOpenBackstage} title="File">
          File
        </button>
        {tabs.map((t) => (
          <button
            key={t.name}
            role="tab"
            aria-selected={t.name === current.name}
            className={t.name === current.name ? "on" : ""}
            onClick={() => {
              setActiveTab(t.name);
              setArmed(null);
            }}
          >
            {t.name}
          </button>
        ))}
      </nav>

      {current.name === "Home" ? (
        <FormatBar format={format} busy={busy} onCommand={onCommand} />
      ) : (
      <div className="ribbon-groups" role="tabpanel" aria-label={`${current.name} commands`}>
        {current.groups.map((g) => (
          <div className="ribbon-group" key={g.name}>
            <div className="ribbon-buttons">
              {g.buttons.map((b) => {
                const ic = iconForCommand(b.cmd.id);
                return (
                  <button
                    key={b.cmd.id}
                    className={`ribbon-btn${ic ? " has-icon" : ""}${armed?.id === b.cmd.id ? " armed" : ""}`}
                    title={ribbonTitle(b)}
                    disabled={busy}
                    onClick={() => click(b)}
                  >
                    {ic && <Icon name={ic} className="rb-icon" />}
                    <span className="rb-label">{b.cmd.label}</span>
                    {b.sub && <span className="rb-sub">{b.sub}</span>}
                    {!b.parameterless && <span className="rb-dots" aria-hidden>…</span>}
                  </button>
                );
              })}
            </div>
            <div className="ribbon-group-name">{g.name}</div>
          </div>
        ))}
      </div>
      )}

      {armed && (
        <ParamEditor
          key={armed.id}
          cmd={armed}
          busy={busy}
          onCancel={() => setArmed(null)}
          onRun={async (params) => {
            await onRun(armed, params);
            setArmed(null);
          }}
        />
      )}
    </div>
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

function FormatBar({
  format,
  busy,
  onCommand,
}: {
  format?: FormatState;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
}) {
  const f = format ?? {};
  const font = typeof f.font === "string" ? f.font : "";
  const size = typeof f.size === "number" ? f.size : null;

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

  return (
    <div className="ribbon-groups formatbar" role="tabpanel" aria-label="Home commands">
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
    </div>
  );
}

function ribbonTitle(b: RibbonButton): string {
  const bits = [b.cmd.id];
  if (b.cmd.shortcut) bits.push(b.cmd.shortcut);
  if (!b.parameterless) bits.push(`params: ${b.cmd.params}`);
  return bits.join("  ·  ");
}

/** A parameter strip for a command that needs arguments: a JSON textarea
 *  prefilled with the engine's own parameter hint, parsed on Run. */
function ParamEditor({
  cmd,
  busy,
  onRun,
  onCancel,
}: {
  cmd: EngineCommand;
  busy: boolean;
  onRun: (params: unknown) => void | Promise<void>;
  onCancel: () => void;
}) {
  const [text, setText] = useState(() => paramTemplate(cmd.params));
  const [error, setError] = useState<string | null>(null);

  function run() {
    let params: unknown;
    try {
      params = text.trim() ? JSON.parse(text) : {};
    } catch {
      setError("Not valid JSON — edit the values and try again.");
      return;
    }
    if (params === null || typeof params !== "object" || Array.isArray(params)) {
      setError("Parameters must be a JSON object, e.g. { \"size\": 14 }.");
      return;
    }
    setError(null);
    void onRun(params);
  }

  return (
    <div className="ribbon-params">
      <div className="rp-head">
        <code>{cmd.id}</code>
        <span className="muted rp-hint">{cmd.params}</span>
      </div>
      <textarea
        className="rp-input"
        rows={2}
        value={text}
        spellCheck={false}
        onChange={(e) => setText(e.target.value)}
        aria-label={`Parameters for ${cmd.label}`}
      />
      {error && <p className="error rp-error">{error}</p>}
      <div className="rp-actions">
        <button className="primary" disabled={busy} onClick={run}>
          Run {cmd.label}
        </button>
        <button className="link" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

/** Best-effort starting JSON for the param editor. The engine's `params` hints
 *  look like `{"size": number}` or carry trailing prose; if the leading `{…}`
 *  parses as JSON we use it, otherwise start from an empty object so the user
 *  fills it in against the hint shown above the box. */
function paramTemplate(hint: string): string {
  const brace = hint.indexOf("{");
  if (brace === -1) return "{}";
  // Take up to the matching-ish closing brace (hints are single-level).
  const end = hint.indexOf("}", brace);
  const slice = end === -1 ? hint.slice(brace) : hint.slice(brace, end + 1);
  try {
    return JSON.stringify(JSON.parse(slice), null, 2);
  } catch {
    return "{}";
  }
}
