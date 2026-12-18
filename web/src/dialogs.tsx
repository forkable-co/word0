// Word-style modal dialogs (Font, Paragraph, Link). Each is a real modal over a
// backdrop; controls are pre-filled from the current state where the engine
// exposes it, and "OK" applies only the fields the user changed, as a sequence
// of engine commands (so no field is clobbered and no two writes race on the
// same version). Styled with the forkable tokens.

import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import type { FormatState } from "./api";

/** Run a list of commands one after another (each awaits the last, so each uses
 *  the version the previous one produced). */
export type RunSeq = (cmds: { command: string; params: unknown }[]) => Promise<void>;

function Modal({
  title,
  onClose,
  onOk,
  okLabel = "OK",
  children,
}: {
  title: string;
  onClose: () => void;
  onOk?: () => void;
  okLabel?: string;
  children: React.ReactNode;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);
  return createPortal(
    <div className="modal-backdrop" onMouseDown={onClose}>
      <div
        className="modal"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onMouseDown={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <h2>{title}</h2>
          <button className="modal-x" onClick={onClose} aria-label="Close">
            ×
          </button>
        </div>
        <div className="modal-body">{children}</div>
        <div className="modal-foot">
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          {onOk && (
            <button className="btn primary" onClick={onOk}>
              {okLabel}
            </button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}

const DIALOG_FONTS = [
  "Aptos",
  "Calibri",
  "Arial",
  "Times New Roman",
  "Georgia",
  "Cambria",
  "Verdana",
  "Courier New",
];
const DIALOG_SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];

const bool = (v: unknown) => v === true;

/** The Font dialog (Home › Font launcher). Pre-filled from the caret's character
 *  formatting; OK applies only what changed via `format.*` commands. */
export function FontDialog({
  format,
  fonts,
  runSeq,
  onClose,
}: {
  format?: FormatState;
  /** Available font families from the engine catalog (`api.fontCatalog`).
   *  Falls back to a small built-in list when the catalog hasn't loaded. */
  fonts?: string[];
  runSeq: RunSeq;
  onClose: () => void;
}) {
  const f = (format ?? {}) as FormatState & Record<string, unknown>;
  const [font, setFont] = useState(typeof f.font === "string" ? f.font : "");
  const [size, setSize] = useState(typeof f.size === "number" ? f.size : 11);
  const [b, setB] = useState(bool(f.bold));
  const [i, setI] = useState(bool(f.italic));
  const [u, setU] = useState(bool(f.underline));
  const [strike, setStrike] = useState(bool(f.strike));
  const [sup, setSup] = useState(bool(f.superscript));
  const [sub, setSub] = useState(bool(f.subscript));
  const [allCaps, setAllCaps] = useState(bool(f.caps));
  const [smallCaps, setSmallCaps] = useState(bool(f.smallCaps));
  const initialColor = typeof f.color === "string" ? f.color : "auto";
  const [color, setColor] = useState(initialColor);

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    if (font && font !== f.font) cmds.push({ command: "format.font", params: { name: font } });
    if (size !== f.size) cmds.push({ command: "format.size", params: { size } });
    if (b !== bool(f.bold)) cmds.push({ command: "format.bold", params: { value: b } });
    if (i !== bool(f.italic)) cmds.push({ command: "format.italic", params: { value: i } });
    if (u !== bool(f.underline)) cmds.push({ command: "format.underline", params: { value: u } });
    if (strike !== bool(f.strike))
      cmds.push({ command: "format.strikethrough", params: { value: strike } });
    if (sup !== bool(f.superscript))
      cmds.push({ command: "format.superscript", params: { value: sup } });
    if (sub !== bool(f.subscript))
      cmds.push({ command: "format.subscript", params: { value: sub } });
    if (allCaps !== bool(f.caps))
      cmds.push({ command: "format.allCaps", params: { value: allCaps } });
    if (smallCaps !== bool(f.smallCaps))
      cmds.push({ command: "format.smallCaps", params: { value: smallCaps } });
    if (color !== initialColor) cmds.push({ command: "format.color", params: { color } });
    void runSeq(cmds).then(onClose);
  };

  // Prefer the engine catalog; fall back to the built-in list before it loads.
  // Always include the current family so a font not in the catalog stays selected.
  const base = fonts && fonts.length ? fonts : DIALOG_FONTS;
  const families = font && !base.includes(font) ? [font, ...base] : base;

  const check = (label: string, on: boolean, set: (v: boolean) => void) => (
    <label className="dlg-check">
      <input type="checkbox" checked={on} onChange={(e) => set(e.target.checked)} />
      {label}
    </label>
  );

  return (
    <Modal title="Font" onClose={onClose} onOk={apply}>
      <div className="dlg-row">
        <label className="dlg-field">
          <span>Font</span>
          <select value={families.includes(font) ? font : ""} onChange={(e) => setFont(e.target.value)}>
            <option value="">{font || "(mixed)"}</option>
            {families.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Size</span>
          <select value={DIALOG_SIZES.includes(size) ? String(size) : ""} onChange={(e) => setSize(Number(e.target.value))}>
            <option value="">{size}</option>
            {DIALOG_SIZES.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Color</span>
          <input
            type="color"
            value={color === "auto" ? "#000000" : `#${color}`}
            onChange={(e) => setColor(e.target.value.slice(1).toUpperCase())}
          />
        </label>
      </div>
      <fieldset className="dlg-effects">
        <legend>Effects</legend>
        {check("Bold", b, setB)}
        {check("Italic", i, setI)}
        {check("Underline", u, setU)}
        {check("Strikethrough", strike, setStrike)}
        {check("Superscript", sup, setSup)}
        {check("Subscript", sub, setSub)}
        {check("All caps", allCaps, setAllCaps)}
        {check("Small caps", smallCaps, setSmallCaps)}
      </fieldset>
      <p className="dlg-preview" style={{
        fontWeight: b ? 700 : 400,
        fontStyle: i ? "italic" : "normal",
        textDecoration: [u ? "underline" : "", strike ? "line-through" : ""].filter(Boolean).join(" ") || "none",
        fontFamily: font || "inherit",
        color: color === "auto" ? "var(--ink)" : `#${color}`,
      }}>
        AaBbCc 123
      </p>
    </Modal>
  );
}

const ALIGNMENTS = [
  { label: "Left", value: "left" },
  { label: "Centered", value: "center" },
  { label: "Right", value: "right" },
  { label: "Justified", value: "justify" },
];
const LINE_SPACINGS = [
  { label: "Single", value: 1 },
  { label: "1.15", value: 1.15 },
  { label: "1.5", value: 1.5 },
  { label: "Double", value: 2 },
];

/** The Paragraph dialog (Home/Layout › Paragraph launcher). The engine does not
 *  expose paragraph state over HTTP yet, so controls start neutral and OK applies
 *  only the ones the user actually changed (tracked per field) — never clobbering
 *  settings left untouched. Pre-filling is a follow-up (needs a paragraph-state
 *  read, which would also drive the ribbon's alignment active-state). */
export function ParagraphDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [align, setAlign] = useState("");
  const [lineSpacing, setLineSpacing] = useState("");
  const [left, setLeft] = useState("");
  const [right, setRight] = useState("");
  const [firstLine, setFirstLine] = useState("");
  const [before, setBefore] = useState("");
  const [after, setAfter] = useState("");

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    if (align) cmds.push({ command: "para.align", params: { value: align } });
    if (lineSpacing) cmds.push({ command: "para.lineSpacing", params: { value: Number(lineSpacing) } });
    const indents: Record<string, number> = {};
    if (left !== "") indents.left = Number(left);
    if (right !== "") indents.right = Number(right);
    if (firstLine !== "") indents.firstLine = Number(firstLine);
    if (Object.keys(indents).length) cmds.push({ command: "para.indents", params: indents });
    const spacing: Record<string, number> = {};
    if (before !== "") spacing.before = Number(before);
    if (after !== "") spacing.after = Number(after);
    if (Object.keys(spacing).length) cmds.push({ command: "para.spacing", params: spacing });
    void runSeq(cmds).then(onClose);
  };

  const num = (label: string, v: string, set: (s: string) => void) => (
    <label className="dlg-field dlg-field-sm">
      <span>{label}</span>
      <input type="number" step="1" value={v} placeholder="—" onChange={(e) => set(e.target.value)} />
    </label>
  );

  return (
    <Modal title="Paragraph" onClose={onClose} onOk={apply}>
      <div className="dlg-row">
        <label className="dlg-field">
          <span>Alignment</span>
          <select value={align} onChange={(e) => setAlign(e.target.value)}>
            <option value="">(unchanged)</option>
            {ALIGNMENTS.map((a) => (
              <option key={a.value} value={a.value}>
                {a.label}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field">
          <span>Line spacing</span>
          <select value={lineSpacing} onChange={(e) => setLineSpacing(e.target.value)}>
            <option value="">(unchanged)</option>
            {LINE_SPACINGS.map((l) => (
              <option key={l.value} value={l.value}>
                {l.label}
              </option>
            ))}
          </select>
        </label>
      </div>
      <fieldset className="dlg-effects">
        <legend>Indentation (points)</legend>
        {num("Left", left, setLeft)}
        {num("Right", right, setRight)}
        {num("First line", firstLine, setFirstLine)}
      </fieldset>
      <fieldset className="dlg-effects">
        <legend>Spacing (points)</legend>
        {num("Before", before, setBefore)}
        {num("After", after, setAfter)}
      </fieldset>
    </Modal>
  );
}

/** The Link dialog (Insert › Link). Inserts a hyperlink at the selection via
 *  `insert.link`; `text` is used when there is no selection to link. */
export function LinkDialog({
  onInsert,
  onClose,
}: {
  onInsert: (url: string, text: string) => void;
  onClose: () => void;
}) {
  const [url, setUrl] = useState("");
  const [text, setText] = useState("");
  const ok = () => {
    const u = url.trim();
    if (!u) return;
    onInsert(u, text.trim());
    onClose();
  };
  return (
    <Modal title="Insert Link" onClose={onClose} onOk={ok} okLabel="Insert">
      <label className="dlg-field dlg-field-wide">
        <span>Address</span>
        <input
          type="url"
          placeholder="https://example.com"
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          autoFocus
        />
      </label>
      <label className="dlg-field dlg-field-wide">
        <span>Text to display (optional)</span>
        <input
          type="text"
          placeholder="Shown instead of the address"
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
      </label>
    </Modal>
  );
}
