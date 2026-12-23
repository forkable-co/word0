// Word-style modal dialogs (Font, Paragraph, Link). Each is a real modal over a
// backdrop; controls are pre-filled from the current state where the engine
// exposes it, and "OK" applies only the fields the user changed, as a sequence
// of engine commands (so no field is clobbered and no two writes race on the
// same version). Styled with the forkable tokens.

import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "./api";
import type {
  CompareMode,
  CompareOptions,
  CompareResult,
  DocumentSummary,
  FormatState,
  ParagraphState,
  SessionState,
  StyleInfo,
  TabStop,
  WordCount,
} from "./api";
import { addRecentFont, getRecentFonts } from "./recentFonts";

/** Run a list of commands one after another (each awaits the last, so each uses
 *  the version the previous one produced). Resolves to the final command's session
 *  state, or null if nothing ran or the sequence failed; callers that only need the
 *  side effects can ignore it. */
export type RunSeq = (cmds: { command: string; params: unknown }[]) => Promise<SessionState | null>;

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
    if (font && font !== f.font) addRecentFont(font);
    void runSeq(cmds).then(onClose);
  };

  // Prefer the engine catalog; fall back to the built-in list before it loads.
  // Always include the current family so a font not in the catalog stays selected.
  const base = fonts && fonts.length ? fonts : DIALOG_FONTS;
  const families = font && !base.includes(font) ? [font, ...base] : base;
  // Recently-used families that are in the catalog, shown first for quick reuse.
  const recents = getRecentFonts().filter((r) => families.includes(r));
  const rest = families.filter((n) => !recents.includes(n));
  // When the chosen font isn't installed, the engine reports the face it's drawn
  // in instead; surface that so the user knows it's substituted.
  const shownAs = typeof f.fontShownAs === "string" ? f.fontShownAs : null;
  const substituted = shownAs !== null && shownAs !== font && font !== "";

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
            {recents.length > 0 && (
              <optgroup label="Recent">
                {recents.map((n) => (
                  <option key={`r-${n}`} value={n}>
                    {n}
                  </option>
                ))}
              </optgroup>
            )}
            <optgroup label="All fonts">
              {rest.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </optgroup>
          </select>
          {substituted && (
            <span className="dlg-hint">Not installed — shown as {shownAs}</span>
          )}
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
  { label: "Distributed", value: "distribute" },
];
const LINE_SPACINGS = [
  { label: "Single", value: 1 },
  { label: "1.15", value: 1.15 },
  { label: "1.5", value: 1.5 },
  { label: "Double", value: 2 },
];

const fmtPt = (n: number | undefined) => (n === undefined ? "" : String(Math.round(n * 100) / 100));

/** The Paragraph dialog (Home/Layout › Paragraph launcher). Controls pre-fill
 *  from the resolved paragraph state at the caret (`paragraph`); OK applies only
 *  the fields the user actually changed (compared against the pre-filled value),
 *  so untouched settings are never clobbered. When no paragraph state is present
 *  the controls start neutral and OK still applies only what was changed. Line
 *  spacing pre-fills only for a plain multiple (the control's options); an
 *  at-least/exact value is left blank rather than misrepresented. */
export function ParagraphDialog({
  paragraph,
  runSeq,
  onClose,
}: {
  paragraph?: ParagraphState | null;
  runSeq: RunSeq;
  onClose: () => void;
}) {
  const p = paragraph ?? null;
  const align0 = p?.align ?? "";
  const spacing0 = p && p.lineSpacing.rule === "multiple" ? String(p.lineSpacing.value) : "";
  const left0 = fmtPt(p?.indentLeft);
  const right0 = fmtPt(p?.indentRight);
  const first0 = fmtPt(p?.indentFirst);
  const before0 = fmtPt(p?.spaceBefore);
  const after0 = fmtPt(p?.spaceAfter);
  const keepNext0 = p?.keepNext ?? false;
  const keepLines0 = p?.keepLines ?? false;
  const breakBefore0 = p?.pageBreakBefore ?? false;
  const widow0 = p?.widowControl ?? true;

  const [align, setAlign] = useState(align0);
  const [lineSpacing, setLineSpacing] = useState(spacing0);
  const [left, setLeft] = useState(left0);
  const [right, setRight] = useState(right0);
  const [firstLine, setFirstLine] = useState(first0);
  const [before, setBefore] = useState(before0);
  const [after, setAfter] = useState(after0);
  const [keepNext, setKeepNext] = useState(keepNext0);
  const [keepLines, setKeepLines] = useState(keepLines0);
  const [breakBefore, setBreakBefore] = useState(breakBefore0);
  const [widow, setWidow] = useState(widow0);

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    if (align && align !== align0) cmds.push({ command: "para.align", params: { value: align } });
    if (lineSpacing && lineSpacing !== spacing0)
      cmds.push({ command: "para.lineSpacing", params: { value: Number(lineSpacing) } });
    const indents: Record<string, number> = {};
    if (left !== "" && left !== left0) indents.left = Number(left);
    if (right !== "" && right !== right0) indents.right = Number(right);
    if (firstLine !== "" && firstLine !== first0) indents.firstLine = Number(firstLine);
    if (Object.keys(indents).length) cmds.push({ command: "para.indents", params: indents });
    const spacing: Record<string, number> = {};
    if (before !== "" && before !== before0) spacing.before = Number(before);
    if (after !== "" && after !== after0) spacing.after = Number(after);
    if (Object.keys(spacing).length) cmds.push({ command: "para.spacing", params: spacing });
    if (keepNext !== keepNext0) cmds.push({ command: "para.keepNext", params: { value: keepNext } });
    if (keepLines !== keepLines0) cmds.push({ command: "para.keepLines", params: { value: keepLines } });
    if (breakBefore !== breakBefore0)
      cmds.push({ command: "para.pageBreakBefore", params: { value: breakBefore } });
    if (widow !== widow0) cmds.push({ command: "para.widowControl", params: { value: widow } });
    void runSeq(cmds).then(onClose);
  };

  const num = (label: string, v: string, set: (s: string) => void) => (
    <label className="dlg-field dlg-field-sm">
      <span>{label}</span>
      <input type="number" step="1" value={v} placeholder="—" onChange={(e) => set(e.target.value)} />
    </label>
  );

  const check = (label: string, on: boolean, set: (v: boolean) => void) => (
    <label className="dlg-check">
      <input type="checkbox" checked={on} onChange={(e) => set(e.target.checked)} />
      {label}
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
      <fieldset className="dlg-effects">
        <legend>Line and page breaks</legend>
        {check("Keep with next", keepNext, setKeepNext)}
        {check("Keep lines together", keepLines, setKeepLines)}
        {check("Page break before", breakBefore, setBreakBefore)}
        {check("Widow/orphan control", widow, setWidow)}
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

/** The New Style dialog (Home › Styles › New). Creates a paragraph style via
 *  `styles.create`; `basedOn` inherits from an existing style and
 *  `fromSelection` seeds it with the caret's current formatting (as Word does).
 *  After creation the caller reloads the style list. */
export function NewStyleDialog({
  styles,
  runSeq,
  onCreated,
  onClose,
}: {
  styles: StyleInfo[];
  runSeq: RunSeq;
  onCreated: () => void;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [basedOn, setBasedOn] = useState("");
  const [fromSelection, setFromSelection] = useState(true);
  const paragraphStyles = styles.filter((s) => s.kind === "paragraph");

  const ok = () => {
    const n = name.trim();
    if (!n) return;
    const params: Record<string, unknown> = { name: n, fromSelection };
    if (basedOn) params.basedOn = basedOn;
    void runSeq([{ command: "styles.create", params }]).then(() => {
      onCreated();
      onClose();
    });
  };

  return (
    <Modal title="New Style" onClose={onClose} onOk={ok} okLabel="Create">
      <label className="dlg-field dlg-field-wide">
        <span>Name</span>
        <input
          type="text"
          placeholder="My Style"
          value={name}
          onChange={(e) => setName(e.target.value)}
          autoFocus
        />
      </label>
      <label className="dlg-field dlg-field-wide">
        <span>Style based on</span>
        <select value={basedOn} onChange={(e) => setBasedOn(e.target.value)}>
          <option value="">(none)</option>
          {paragraphStyles.map((s) => (
            <option key={s.id} value={s.name}>
              {s.name}
            </option>
          ))}
        </select>
      </label>
      <label className="dlg-check">
        <input
          type="checkbox"
          checked={fromSelection}
          onChange={(e) => setFromSelection(e.target.checked)}
        />
        Use the current selection's formatting
      </label>
    </Modal>
  );
}

const TAB_ALIGNS: TabStop["align"][] = ["left", "center", "right", "decimal", "bar"];
const TAB_LEADERS: TabStop["leader"][] = ["none", "dot", "hyphen", "underscore", "middleDot"];
const LEADER_LABELS: Record<TabStop["leader"], string> = {
  none: "(none)",
  dot: "……",
  hyphen: "----",
  underscore: "____",
  middleDot: "····",
};

/** The Tabs dialog (Paragraph › Tabs). Edits the paragraph's direct tab stops —
 *  pre-filled from the resolved stops at the caret — and OK replaces them via
 *  `para.tabs { tabs }`. A new stop defaults to left/none; "Clear all" empties
 *  the list. */
export function TabsDialog({
  paragraph,
  runSeq,
  onClose,
}: {
  paragraph?: ParagraphState | null;
  runSeq: RunSeq;
  onClose: () => void;
}) {
  const [stops, setStops] = useState<TabStop[]>(() =>
    [...(paragraph?.tabs ?? [])].sort((a, b) => a.pos - b.pos),
  );
  const [pos, setPos] = useState("");

  const addStop = () => {
    const p = Number(pos);
    if (pos.trim() === "" || Number.isNaN(p)) return;
    const added: TabStop = { pos: p, align: "left", leader: "none" };
    setStops((cur) => [...cur.filter((s) => s.pos !== p), added].sort((a, b) => a.pos - b.pos));
    setPos("");
  };
  const removeStop = (p: number) => setStops((cur) => cur.filter((s) => s.pos !== p));
  const setField = (p: number, patch: Partial<TabStop>) =>
    setStops((cur) => cur.map((s) => (s.pos === p ? { ...s, ...patch } : s)));

  const apply = () => void runSeq([{ command: "para.tabs", params: { tabs: stops } }]).then(onClose);

  return (
    <Modal title="Tabs" onClose={onClose} onOk={apply}>
      <div className="dlg-row">
        <label className="dlg-field dlg-field-sm">
          <span>Tab stop (points)</span>
          <input
            type="number"
            step="1"
            value={pos}
            placeholder="e.g. 72"
            onChange={(e) => setPos(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addStop();
              }
            }}
          />
        </label>
        <button type="button" className="btn" onClick={addStop} style={{ alignSelf: "flex-end" }}>
          Set
        </button>
        <button
          type="button"
          className="btn"
          onClick={() => setStops([])}
          style={{ alignSelf: "flex-end" }}
        >
          Clear all
        </button>
      </div>
      {stops.length === 0 ? (
        <p className="dlg-preview">No tab stops.</p>
      ) : (
        <ul className="dlg-tablist">
          {stops.map((s) => (
            <li key={s.pos} className="dlg-row">
              <span className="dlg-field-sm">{s.pos} pt</span>
              <select value={s.align} onChange={(e) => setField(s.pos, { align: e.target.value as TabStop["align"] })}>
                {TAB_ALIGNS.map((a) => (
                  <option key={a} value={a}>
                    {a}
                  </option>
                ))}
              </select>
              <select value={s.leader} onChange={(e) => setField(s.pos, { leader: e.target.value as TabStop["leader"] })}>
                {TAB_LEADERS.map((l) => (
                  <option key={l} value={l}>
                    {LEADER_LABELS[l]}
                  </option>
                ))}
              </select>
              <button type="button" className="btn" onClick={() => removeStop(s.pos)} aria-label={`Clear ${s.pos} pt stop`}>
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
    </Modal>
  );
}

const BORDER_KINDS = [
  { label: "None", value: "none" },
  { label: "Box (outside)", value: "outside" },
  { label: "All (with inside)", value: "all" },
  { label: "Top", value: "top" },
  { label: "Bottom", value: "bottom" },
  { label: "Left", value: "left" },
  { label: "Right", value: "right" },
];
const BORDER_STYLES = ["single", "double", "dotted", "dashed", "thick", "triple", "dotDash", "wave"];

/** The Borders & Shading dialog (Home › Paragraph › Borders). Applies a border
 *  preset (`para.borders`) and/or a shading fill (`para.shading`) to the selected
 *  paragraphs. Borders are apply-oriented (the engine resolves the existing set),
 *  so controls start at sensible defaults rather than pre-filling. */
export function BordersShadingDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [kind, setKind] = useState("");
  const [style, setStyle] = useState("single");
  const [width, setWidth] = useState("1");
  const [borderColor, setBorderColor] = useState("000000");
  const [shade, setShade] = useState(false);
  const [fill, setFill] = useState("FFFF00");

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    if (kind) {
      const params: Record<string, unknown> = { kind };
      if (kind !== "none") {
        params.style = style;
        if (width.trim() !== "") params.width = Number(width);
        params.color = borderColor;
      }
      cmds.push({ command: "para.borders", params });
    }
    if (shade) cmds.push({ command: "para.shading", params: { color: fill } });
    void runSeq(cmds).then(onClose);
  };

  return (
    <Modal title="Borders and Shading" onClose={onClose} onOk={apply} okLabel="Apply">
      <fieldset className="dlg-effects">
        <legend>Borders</legend>
        <label className="dlg-field">
          <span>Setting</span>
          <select value={kind} onChange={(e) => setKind(e.target.value)}>
            <option value="">(leave unchanged)</option>
            {BORDER_KINDS.map((k) => (
              <option key={k.value} value={k.value}>
                {k.label}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field">
          <span>Style</span>
          <select value={style} disabled={!kind || kind === "none"} onChange={(e) => setStyle(e.target.value)}>
            {BORDER_STYLES.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Width (pt)</span>
          <input
            type="number"
            step="0.5"
            min="0"
            value={width}
            disabled={!kind || kind === "none"}
            onChange={(e) => setWidth(e.target.value)}
          />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Colour</span>
          <input
            type="color"
            value={`#${borderColor}`}
            disabled={!kind || kind === "none"}
            onChange={(e) => setBorderColor(e.target.value.slice(1).toUpperCase())}
          />
        </label>
      </fieldset>
      <fieldset className="dlg-effects">
        <legend>Shading</legend>
        <label className="dlg-check">
          <input type="checkbox" checked={shade} onChange={(e) => setShade(e.target.checked)} />
          Fill
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Colour</span>
          <input
            type="color"
            value={`#${fill}`}
            disabled={!shade}
            onChange={(e) => setFill(e.target.value.slice(1).toUpperCase())}
          />
        </label>
      </fieldset>
    </Modal>
  );
}

const MARGIN_PRESETS = [
  { label: "Normal", value: "normal" },
  { label: "Narrow", value: "narrow" },
  { label: "Moderate", value: "moderate" },
  { label: "Wide", value: "wide" },
  { label: "Mirrored", value: "mirrored" },
];
const PAPER_SIZES = ["Letter", "Legal", "Tabloid", "A3", "A4", "A5", "Executive"];

/** The Page Setup dialog (Layout › Page Setup). Margins and orientation pre-fill
 *  from the current section (`document.pageSetup`); OK applies only what the user
 *  changed from those baselines (a margins preset overrides the custom fields),
 *  so untouched settings aren't clobbered. Paper size stays opt-in — the section
 *  carries dimensions, not a size name, so it isn't reverse-mapped. */
export function PageSetupDialog({
  id,
  runSeq,
  onClose,
}: {
  id: string;
  runSeq: RunSeq;
  onClose: () => void;
}) {
  const [preset, setPreset] = useState("");
  const [top, setTop] = useState("");
  const [bottom, setBottom] = useState("");
  const [left, setLeft] = useState("");
  const [right, setRight] = useState("");
  const [orientation, setOrientation] = useState("");
  const [size, setSize] = useState("");
  // Pre-filled baselines (from the current section), so OK applies only changes.
  const [base, setBase] = useState<{
    top: string;
    bottom: string;
    left: string;
    right: string;
    orientation: string;
  } | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .pageSetup(id)
      .then((p) => {
        if (cancelled) return;
        const r = (n: number) => String(Math.round(n));
        const o = p.landscape ? "landscape" : "portrait";
        setTop(r(p.marginTop));
        setBottom(r(p.marginBottom));
        setLeft(r(p.marginLeft));
        setRight(r(p.marginRight));
        setOrientation(o);
        setBase({ top: r(p.marginTop), bottom: r(p.marginBottom), left: r(p.marginLeft), right: r(p.marginRight), orientation: o });
      })
      .catch(() => {
        /* no pre-fill: fields stay blank, opt-in like before */
      });
    return () => {
      cancelled = true;
    };
  }, [id]);

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    if (size) cmds.push({ command: "layout.size", params: { name: size } });
    if (orientation && orientation !== base?.orientation)
      cmds.push({ command: "layout.orientation", params: { value: orientation } });
    if (preset) {
      cmds.push({ command: "layout.margins", params: { preset } });
    } else {
      const m: Record<string, number> = {};
      if (top !== "" && top !== base?.top) m.top = Number(top);
      if (bottom !== "" && bottom !== base?.bottom) m.bottom = Number(bottom);
      if (left !== "" && left !== base?.left) m.left = Number(left);
      if (right !== "" && right !== base?.right) m.right = Number(right);
      if (Object.keys(m).length) cmds.push({ command: "layout.margins", params: m });
    }
    void runSeq(cmds).then(onClose);
  };

  const num = (label: string, v: string, set: (s: string) => void) => (
    <label className="dlg-field dlg-field-sm">
      <span>{label}</span>
      <input
        type="number"
        step="1"
        value={v}
        placeholder="—"
        disabled={!!preset}
        onChange={(e) => set(e.target.value)}
      />
    </label>
  );

  return (
    <Modal title="Page Setup" onClose={onClose} onOk={apply} okLabel="Apply">
      <div className="dlg-row">
        <label className="dlg-field">
          <span>Orientation</span>
          <select value={orientation} onChange={(e) => setOrientation(e.target.value)}>
            <option value="">(unchanged)</option>
            <option value="portrait">Portrait</option>
            <option value="landscape">Landscape</option>
          </select>
        </label>
        <label className="dlg-field">
          <span>Paper size</span>
          <select value={size} onChange={(e) => setSize(e.target.value)}>
            <option value="">(unchanged)</option>
            {PAPER_SIZES.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
        </label>
      </div>
      <fieldset className="dlg-effects">
        <legend>Margins</legend>
        <label className="dlg-field">
          <span>Preset</span>
          <select value={preset} onChange={(e) => setPreset(e.target.value)}>
            <option value="">(custom below)</option>
            {MARGIN_PRESETS.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </select>
        </label>
      </fieldset>
      <fieldset className="dlg-effects">
        <legend>Custom margins (points)</legend>
        {num("Top", top, setTop)}
        {num("Bottom", bottom, setBottom)}
        {num("Left", left, setLeft)}
        {num("Right", right, setRight)}
      </fieldset>
    </Modal>
  );
}

/** The Columns dialog (Layout › Page Setup › More Columns). Sets the column
 *  count, spacing and an optional line between via `layout.columns`. With "Equal
 *  column width" off, each column's width and the gap after it are given
 *  individually (the engine's `widths` form, which also sets the count). */
export function ColumnsDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [count, setCount] = useState(1);
  const [space, setSpace] = useState("36");
  const [separator, setSeparator] = useState(false);
  const [equal, setEqual] = useState(true);
  // Per-column [width, space-after] in points, used when widths are unequal.
  const [widths, setWidths] = useState<[string, string][]>([["234", "36"]]);

  // Keep the per-column rows in step with the count (default a sensible width).
  const setColumnCount = (n: number) => {
    const c = Math.max(1, Math.min(12, n || 1));
    setCount(c);
    setWidths((cur) => {
      const next = cur.slice(0, c);
      while (next.length < c) next.push(["234", "36"]);
      return next;
    });
  };
  const setWidthField = (i: number, j: 0 | 1, v: string) =>
    setWidths((cur) => cur.map((row, k) => (k === i ? ((j === 0 ? [v, row[1]] : [row[0], v]) as [string, string]) : row)));

  const apply = () => {
    const params: Record<string, unknown> = { separator };
    if (equal) {
      params.count = count;
      if (space.trim() !== "") params.space = Number(space);
    } else {
      // [[width, space-after], …] — sets the count itself.
      params.widths = widths.map(([w, s]) => [Number(w) || 0, Number(s) || 0]);
    }
    void runSeq([{ command: "layout.columns", params }]).then(onClose);
  };

  return (
    <Modal title="Columns" onClose={onClose} onOk={apply} okLabel="Apply">
      <div className="dlg-row">
        <label className="dlg-field dlg-field-sm">
          <span>Number of columns</span>
          <input
            type="number"
            min="1"
            max="12"
            step="1"
            value={count}
            onChange={(e) => setColumnCount(Number(e.target.value))}
          />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Spacing (points)</span>
          <input
            type="number"
            min="0"
            step="1"
            value={space}
            disabled={!equal}
            onChange={(e) => setSpace(e.target.value)}
          />
        </label>
      </div>
      <label className="dlg-check">
        <input type="checkbox" checked={equal} onChange={(e) => setEqual(e.target.checked)} />
        Equal column width
      </label>
      {!equal && (
        <fieldset className="dlg-effects">
          <legend>Column widths (points)</legend>
          {widths.map((row, i) => (
            <div className="dlg-row" key={i}>
              <span className="dlg-field-sm">Col {i + 1}</span>
              <label className="dlg-field-sm">
                <span>Width</span>
                <input type="number" min="0" step="1" value={row[0]} onChange={(e) => setWidthField(i, 0, e.target.value)} />
              </label>
              <label className="dlg-field-sm">
                <span>Space after</span>
                <input
                  type="number"
                  min="0"
                  step="1"
                  value={row[1]}
                  disabled={i === widths.length - 1}
                  onChange={(e) => setWidthField(i, 1, e.target.value)}
                />
              </label>
            </div>
          ))}
        </fieldset>
      )}
      <label className="dlg-check">
        <input type="checkbox" checked={separator} onChange={(e) => setSeparator(e.target.checked)} />
        Line between columns
      </label>
    </Modal>
  );
}

/** The Word Count dialog (Review › Proofing › Word Count). Reads document
 *  statistics (`document.wordCount`) and shows them read-only. */
export function WordCountDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const [wc, setWc] = useState<WordCount | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let cancelled = false;
    api
      .wordCount(id)
      .then((w) => !cancelled && setWc(w))
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
    };
  }, [id]);

  const row = (label: string, value: number) => (
    <div className="dlg-row">
      <span className="dlg-field">{label}</span>
      <span className="dlg-field-sm">{value.toLocaleString()}</span>
    </div>
  );

  return (
    <Modal title="Word Count" onClose={onClose}>
      {failed ? (
        <p className="dlg-preview">Couldn't read the word count.</p>
      ) : !wc ? (
        <p className="dlg-preview">Counting…</p>
      ) : (
        <div className="dlg-stats">
          {row("Pages", wc.pages)}
          {row("Words", wc.words)}
          {row("Characters (no spaces)", wc.characters)}
          {row("Characters (with spaces)", wc.charactersWithSpaces)}
          {row("Paragraphs", wc.paragraphs)}
          {row("Lines", wc.lines)}
        </div>
      )}
    </Modal>
  );
}

/** The Go To dialog (Home › Editing › Find → Go To). Jumps to a page via
 *  `edit.goto`. */
export function GoToDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [page, setPage] = useState("");
  const go = () => {
    const p = Number(page);
    if (page.trim() === "" || Number.isNaN(p)) return;
    void runSeq([{ command: "edit.goto", params: { page: p } }]).then(onClose);
  };
  return (
    <Modal title="Go To" onClose={onClose} onOk={go} okLabel="Go">
      <label className="dlg-field dlg-field-wide">
        <span>Page number</span>
        <input
          type="number"
          min="1"
          step="1"
          value={page}
          placeholder="e.g. 3"
          autoFocus
          onChange={(e) => setPage(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              go();
            }
          }}
        />
      </label>
    </Modal>
  );
}

const LINE_NUMBER_MODES = [
  { label: "None", value: "none" },
  { label: "Continuous", value: "continuous" },
  { label: "Restart each page", value: "restartPage" },
  { label: "Restart each section", value: "restartSection" },
];

/** The Line Numbers dialog (Layout › Page Setup › Line Numbers). Sets the line-
 *  numbering mode and options via `layout.lineNumbers`. */
export function LineNumbersDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [mode, setMode] = useState("continuous");
  const [start, setStart] = useState("1");
  const [countBy, setCountBy] = useState("1");

  const apply = () => {
    const params: Record<string, unknown> = { value: mode };
    if (mode !== "none") {
      if (start.trim() !== "") params.start = Number(start);
      if (countBy.trim() !== "") params.countBy = Number(countBy);
    }
    void runSeq([{ command: "layout.lineNumbers", params }]).then(onClose);
  };

  return (
    <Modal title="Line Numbers" onClose={onClose} onOk={apply} okLabel="Apply">
      <label className="dlg-field dlg-field-wide">
        <span>Numbering</span>
        <select value={mode} onChange={(e) => setMode(e.target.value)}>
          {LINE_NUMBER_MODES.map((m) => (
            <option key={m.value} value={m.value}>
              {m.label}
            </option>
          ))}
        </select>
      </label>
      <div className="dlg-row">
        <label className="dlg-field dlg-field-sm">
          <span>Start at</span>
          <input type="number" min="1" step="1" value={start} disabled={mode === "none"} onChange={(e) => setStart(e.target.value)} />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Count by</span>
          <input type="number" min="1" step="1" value={countBy} disabled={mode === "none"} onChange={(e) => setCountBy(e.target.value)} />
        </label>
      </div>
    </Modal>
  );
}

/** The Hyphenation dialog (Layout › Page Setup › Hyphenation). Toggles automatic
 *  hyphenation and its options via `layout.hyphenation`. */
export function HyphenationDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [automatic, setAutomatic] = useState(true);
  const [caps, setCaps] = useState(true);
  const [zone, setZone] = useState("");
  const [limit, setLimit] = useState("");

  const apply = () => {
    const params: Record<string, unknown> = { value: automatic, caps };
    if (zone.trim() !== "") params.zone = Number(zone);
    if (limit.trim() !== "") params.limit = Number(limit);
    void runSeq([{ command: "layout.hyphenation", params }]).then(onClose);
  };

  return (
    <Modal title="Hyphenation" onClose={onClose} onOk={apply} okLabel="Apply">
      <label className="dlg-check">
        <input type="checkbox" checked={automatic} onChange={(e) => setAutomatic(e.target.checked)} />
        Automatically hyphenate document
      </label>
      <label className="dlg-check">
        <input type="checkbox" checked={caps} onChange={(e) => setCaps(e.target.checked)} />
        Hyphenate words in CAPITALS
      </label>
      <div className="dlg-row">
        <label className="dlg-field dlg-field-sm">
          <span>Hyphenation zone (pt)</span>
          <input type="number" min="0" step="1" value={zone} placeholder="auto" onChange={(e) => setZone(e.target.value)} />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Consecutive hyphens (0 = no limit)</span>
          <input type="number" min="0" step="1" value={limit} placeholder="—" onChange={(e) => setLimit(e.target.value)} />
        </label>
      </div>
    </Modal>
  );
}

/** The Modify Style dialog (Styles pane › Modify). Renames a style, sets the
 *  "style for following paragraph", and can update the style to match the current
 *  selection's formatting — the clean engine primitives (`styles.modify`,
 *  `styles.updateToMatch`), rather than a full in-dialog property editor. */
export function ModifyStyleDialog({
  style,
  styles,
  runSeq,
  onDone,
  onClose,
}: {
  style: StyleInfo;
  styles: StyleInfo[];
  runSeq: RunSeq;
  onDone: () => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(style.name);
  const [next, setNext] = useState(style.next ?? "");
  const [updateToMatch, setUpdateToMatch] = useState(false);
  const others = styles.filter((s) => s.kind === "paragraph");

  const apply = () => {
    const cmds: { command: string; params: unknown }[] = [];
    const n = name.trim();
    if (n && n !== style.name) cmds.push({ command: "styles.modify", params: { style: style.id, name: n } });
    if (next && next !== (style.next ?? ""))
      cmds.push({ command: "styles.modify", params: { style: style.id, next } });
    if (updateToMatch) cmds.push({ command: "styles.updateToMatch", params: { style: style.id } });
    void runSeq(cmds).then(() => {
      onDone();
      onClose();
    });
  };

  return (
    <Modal title={`Modify Style — ${style.name}`} onClose={onClose} onOk={apply} okLabel="Apply">
      <label className="dlg-field dlg-field-wide">
        <span>Name</span>
        <input
          type="text"
          value={name}
          disabled={style.builtin}
          onChange={(e) => setName(e.target.value)}
        />
      </label>
      {style.builtin && <span className="dlg-hint">Built-in styles can't be renamed.</span>}
      <label className="dlg-field dlg-field-wide">
        <span>Style for following paragraph</span>
        <select value={next} onChange={(e) => setNext(e.target.value)}>
          <option value="">(unchanged)</option>
          {others.map((s) => (
            <option key={s.id} value={s.name}>
              {s.name}
            </option>
          ))}
        </select>
      </label>
      <label className="dlg-check">
        <input
          type="checkbox"
          checked={updateToMatch}
          onChange={(e) => setUpdateToMatch(e.target.checked)}
        />
        Update the style to match the current selection's formatting
      </label>
    </Modal>
  );
}

const BULLET_CHARS = ["•", "◦", "▪", "‣", "–", "»", "★", "✓"];

/** Define New Bullet (Home › Paragraph › Bullets › Define New). Creates a bullet
 *  list on the selected paragraphs with a chosen glyph and formatting, via
 *  `para.defineBullet`. */
export function DefineBulletDialog({
  fonts,
  runSeq,
  onClose,
}: {
  fonts?: string[];
  runSeq: RunSeq;
  onClose: () => void;
}) {
  const [char, setChar] = useState("•");
  const [font, setFont] = useState("");
  const [size, setSize] = useState("");
  const [b, setB] = useState(false);
  const [i, setI] = useState(false);
  const [color, setColor] = useState("auto");
  const families = fonts && fonts.length ? fonts : DIALOG_FONTS;

  const apply = () => {
    const params: Record<string, unknown> = { char: char || "•" };
    if (font) params.font = font;
    if (size.trim() !== "") params.size = Number(size);
    if (b) params.bold = true;
    if (i) params.italic = true;
    if (color !== "auto") params.color = color;
    void runSeq([{ command: "para.defineBullet", params }]).then(onClose);
  };

  return (
    <Modal title="Define New Bullet" onClose={onClose} onOk={apply} okLabel="OK">
      <div className="dlg-row">
        <label className="dlg-field dlg-field-sm">
          <span>Bullet</span>
          <input type="text" maxLength={2} value={char} onChange={(e) => setChar(e.target.value)} />
        </label>
        <div className="dlg-bullets">
          {BULLET_CHARS.map((c) => (
            <button
              type="button"
              key={c}
              className={`dlg-bullet${char === c ? " active" : ""}`}
              onClick={() => setChar(c)}
              aria-label={`Bullet ${c}`}
            >
              {c}
            </button>
          ))}
        </div>
      </div>
      <div className="dlg-row">
        <label className="dlg-field">
          <span>Font</span>
          <select value={font} onChange={(e) => setFont(e.target.value)}>
            <option value="">(text's font)</option>
            {families.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Size (pt)</span>
          <input type="number" min="1" step="1" value={size} placeholder="—" onChange={(e) => setSize(e.target.value)} />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Colour</span>
          <input
            type="color"
            value={color === "auto" ? "#000000" : `#${color}`}
            onChange={(e) => setColor(e.target.value.slice(1).toUpperCase())}
          />
        </label>
      </div>
      <fieldset className="dlg-effects">
        <legend>Effects</legend>
        <label className="dlg-check">
          <input type="checkbox" checked={b} onChange={(e) => setB(e.target.checked)} />
          Bold
        </label>
        <label className="dlg-check">
          <input type="checkbox" checked={i} onChange={(e) => setI(e.target.checked)} />
          Italic
        </label>
      </fieldset>
      <p className="dlg-preview" style={{ fontFamily: font || "inherit", fontWeight: b ? 700 : 400, fontStyle: i ? "italic" : "normal", color: color === "auto" ? "var(--ink)" : `#${color}` }}>
        {char || "•"} List item
      </p>
    </Modal>
  );
}

const NUMBER_FORMATS = [
  { label: "1, 2, 3, …", value: "decimal" },
  { label: "I, II, III, …", value: "upperRoman" },
  { label: "i, ii, iii, …", value: "lowerRoman" },
  { label: "A, B, C, …", value: "upperLetter" },
  { label: "a, b, c, …", value: "lowerLetter" },
];

/** Define New Number Format (Home › Paragraph › Numbering › Define New). Creates
 *  a numbered list on the selection with a chosen format, number text and start,
 *  via `para.defineNumber`. The `%1` in the text is replaced by the number. */
export function DefineNumberDialog({ runSeq, onClose }: { runSeq: RunSeq; onClose: () => void }) {
  const [format, setFormat] = useState("decimal");
  const [text, setText] = useState("%1.");
  const [start, setStart] = useState("1");

  const apply = () => {
    const params: Record<string, unknown> = { format, text: text || "%1." };
    if (start.trim() !== "") params.start = Number(start);
    void runSeq([{ command: "para.defineNumber", params }]).then(onClose);
  };

  return (
    <Modal title="Define New Number Format" onClose={onClose} onOk={apply} okLabel="OK">
      <label className="dlg-field dlg-field-wide">
        <span>Number style</span>
        <select value={format} onChange={(e) => setFormat(e.target.value)}>
          {NUMBER_FORMATS.map((f) => (
            <option key={f.value} value={f.value}>
              {f.label}
            </option>
          ))}
        </select>
      </label>
      <div className="dlg-row">
        <label className="dlg-field">
          <span>Number format (%1 = the number)</span>
          <input type="text" value={text} onChange={(e) => setText(e.target.value)} />
        </label>
        <label className="dlg-field dlg-field-sm">
          <span>Start at</span>
          <input type="number" min="1" step="1" value={start} onChange={(e) => setStart(e.target.value)} />
        </label>
      </div>
    </Modal>
  );
}

/** Compare / Combine (Review › Compare). The live session holds one document, so
 *  the revised side is supplied either by picking another of the user's
 *  documents or by uploading a `.docx` — Word's two "revised document" sources.
 *  The tracked-changes result is a new document the user owns; on success we
 *  show the change count (and any options the engine couldn't honour) and open
 *  it. `id` is the original document. */
export function CompareDialog({
  id,
  onClose,
  onOpen,
}: {
  id: string;
  onClose: () => void;
  onOpen: (id: string) => void;
}) {
  const [docs, setDocs] = useState<DocumentSummary[]>([]);
  const [source, setSource] = useState<"pick" | "upload">("pick");
  const [mode, setMode] = useState<CompareMode>("compare");
  const [revisedId, setRevisedId] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [caseChanges, setCaseChanges] = useState(true);
  const [whiteSpace, setWhiteSpace] = useState(true);
  const [formatting, setFormatting] = useState(true);
  const [level, setLevel] = useState<"word" | "character">("word");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<CompareResult | null>(null);

  useEffect(() => {
    void api.listDocuments().then(
      (all) => setDocs(all.filter((d) => d.id !== id)),
      () => setError("Could not list your documents to choose from."),
    );
  }, [id]);

  const verb = mode === "combine" ? "Combine" : "Compare";

  const submit = () => {
    if (busy) return;
    setError(null);
    const opts: CompareOptions = {
      mode,
      title: title.trim() || undefined,
      caseChanges,
      whiteSpace,
      formatting,
      level,
    };
    let run: Promise<CompareResult> | null = null;
    if (source === "upload") {
      if (!file) {
        setError("Choose a .docx file to compare against.");
        return;
      }
      run = api.compareUpload(id, file, opts);
    } else {
      if (!revisedId) {
        setError("Choose a document to compare against.");
        return;
      }
      run = api.compare(id, revisedId, opts);
    }
    setBusy(true);
    void run.then(
      (r) => {
        setResult(r);
        setBusy(false);
      },
      (e) => {
        setError(e instanceof Error ? e.message : "Comparison failed.");
        setBusy(false);
      },
    );
  };

  if (result) {
    return (
      <Modal
        title={`${verb} — result`}
        onClose={onClose}
        okLabel="Open result"
        onOk={() => {
          onOpen(result.id);
          onClose();
        }}
      >
        <p className="dlg-stats">
          {result.changes === 0
            ? "No differences found."
            : `${result.changes} change${result.changes === 1 ? "" : "s"} tracked, labelled “${result.author}”.`}
        </p>
        {result.not_honoured.length > 0 && (
          <p className="dlg-hint">Not compared yet: {result.not_honoured.join(", ")}.</p>
        )}
        <p className="dlg-hint">Saved as a new document, “{result.title}”.</p>
      </Modal>
    );
  }

  return (
    <Modal
      title="Compare / Combine"
      onClose={onClose}
      okLabel={busy ? "Comparing…" : verb}
      onOk={submit}
    >
      <fieldset className="dlg-effects dlg-stack">
        <legend>Operation</legend>
        <label className="dlg-check">
          <input
            type="radio"
            name="cmp-mode"
            checked={mode === "compare"}
            onChange={() => setMode("compare")}
          />
          Compare — show the differences between two drafts as tracked changes
        </label>
        <label className="dlg-check">
          <input
            type="radio"
            name="cmp-mode"
            checked={mode === "combine"}
            onChange={() => setMode("combine")}
          />
          Combine — merge two reviewers’ tracked changes into one
        </label>
      </fieldset>

      <fieldset className="dlg-effects dlg-stack">
        <legend>Revised document</legend>
        <label className="dlg-check">
          <input
            type="radio"
            name="cmp-src"
            checked={source === "pick"}
            onChange={() => setSource("pick")}
          />
          Choose from my documents
        </label>
        {source === "pick" && (
          <label className="dlg-field">
            <span>Document</span>
            <select value={revisedId} onChange={(e) => setRevisedId(e.target.value)}>
              <option value="">Select a document…</option>
              {docs.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.title}
                </option>
              ))}
            </select>
          </label>
        )}
        <label className="dlg-check">
          <input
            type="radio"
            name="cmp-src"
            checked={source === "upload"}
            onChange={() => setSource("upload")}
          />
          Upload a .docx file
        </label>
        {source === "upload" && (
          <label className="dlg-field">
            <span>File</span>
            <input
              type="file"
              accept=".docx,application/vnd.openxmlformats-officedocument.wordprocessingml.document"
              onChange={(e) => setFile(e.target.files?.[0] ?? null)}
            />
          </label>
        )}
      </fieldset>

      <details className="dlg-more">
        <summary>More options</summary>
        <label className="dlg-check">
          <input type="checkbox" checked={caseChanges} onChange={(e) => setCaseChanges(e.target.checked)} />
          Count case-only changes
        </label>
        <label className="dlg-check">
          <input type="checkbox" checked={whiteSpace} onChange={(e) => setWhiteSpace(e.target.checked)} />
          Count white-space-only changes
        </label>
        <label className="dlg-check">
          <input type="checkbox" checked={formatting} onChange={(e) => setFormatting(e.target.checked)} />
          Track formatting differences
        </label>
        <div className="dlg-row">
          <label className="dlg-field">
            <span>Granularity</span>
            <select value={level} onChange={(e) => setLevel(e.target.value as "word" | "character")}>
              <option value="word">Word level</option>
              <option value="character">Character level</option>
            </select>
          </label>
          <label className="dlg-field">
            <span>Result title (optional)</span>
            <input
              type="text"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
              placeholder={`${verb}: …`}
            />
          </label>
        </div>
      </details>

      {error && (
        <p className="dlg-hint" role="alert">
          {error}
        </p>
      )}
    </Modal>
  );
}
