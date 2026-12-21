// The WordCraft-style command ribbon. A fixed tab strip (File + the WordCraft
// tabs); the Home tab is a live formatting toolbar (FormatBar) and the other tabs
// render their curated group/button layout (ribbonLayout.ts, translated from
// WordCraft's ribbon source). Buttons run engine commands; dialog/window commands
// that aren't on the HTTP surface yet render disabled.

import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { EngineCommand, FormatState, ParagraphState, StyleInfo } from "./api";
import { Icon } from "./Icon";
import { iconForCommand } from "./icons";
import { RIBBON_LAYOUT, TABLE_TAB, isUnavailable, type RibbonChoice, type RibbonItemDef } from "./ribbonLayout";
import { addRecentFont, getRecentFonts } from "./recentFonts";

// Registry-sourced enrichment for the (curated) ribbon buttons: labels/shortcuts
// from the engine catalog and the live disabled set. The layout stays curated;
// only this volatile truth comes from the engine so it can't drift.
export type RibbonEnrich = {
  cmdMeta: Map<string, EngineCommand>;
  disabledCommands: Set<string>;
};

// A button's tooltip (label + the engine's shortcut, if any) and whether the
// engine currently disables it.
function enrichButton(
  enrich: RibbonEnrich,
  id: string,
  label: string,
): { title: string; disabledByEngine: boolean } {
  const shortcut = enrich.cmdMeta.get(id)?.shortcut;
  return {
    title: shortcut ? `${label} (${shortcut})` : label,
    disabledByEngine: enrich.disabledCommands.has(id),
  };
}

// A small dropdown-menu controller: open state, refs for the trigger button and
// the menu panel, and close-on-outside-click / close-on-Escape. The menu panel
// is portalled to <body> (below), so it must be checked separately from the
// button when deciding whether a click landed outside.
function useMenu() {
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (btnRef.current?.contains(t) || menuRef.current?.contains(t)) return;
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return { open, setOpen, btnRef, menuRef };
}

// A panel portalled to <body> with fixed positioning anchored under the trigger
// button, so the ribbon's horizontal scroll container (overflow) never clips it.
function MenuPortal({
  anchor,
  menuRef,
  className,
  children,
}: {
  anchor: HTMLButtonElement | null;
  menuRef: React.RefObject<HTMLDivElement | null>;
  className: string;
  children: React.ReactNode;
}) {
  const r = anchor?.getBoundingClientRect();
  const style: React.CSSProperties = r
    ? { position: "fixed", top: r.bottom + 2, left: r.left }
    : { position: "fixed", visibility: "hidden" };
  return createPortal(
    <div className={className} role="menu" ref={menuRef} style={style}>
      {children}
    </div>,
    document.body,
  );
}

// The menu panel for a ribbon dropdown: one item per choice.
function RibbonMenu({
  anchor,
  menuRef,
  choices,
  busy,
  onPick,
}: {
  anchor: HTMLButtonElement | null;
  menuRef: React.RefObject<HTMLDivElement | null>;
  choices: RibbonChoice[];
  busy: boolean;
  onPick: (params: unknown) => void;
}) {
  return (
    <MenuPortal anchor={anchor} menuRef={menuRef} className="ribbon-menu">
      {choices.map((c) => (
        <button
          key={c.label}
          role="menuitem"
          className="ribbon-menu-item"
          disabled={busy}
          onClick={() => onPick(c.params)}
        >
          {c.icon && <Icon name={c.icon} className="rb-menu-icon" />}
          <span>{c.label}</span>
        </button>
      ))}
    </MenuPortal>
  );
}

// Word-style "Insert Table" grid: hover to size, click to insert an R×C table
// (engine `insert.table {rows, cols}`).
const TABLE_GRID_COLS = 10;
const TABLE_GRID_ROWS = 8;

function TableGridButton({
  item,
  busy,
  onCommand,
}: {
  item: RibbonItemDef;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
}) {
  const menu = useMenu();
  const [hover, setHover] = useState<{ r: number; c: number } | null>(null);
  const ic = item.icon ?? iconForCommand(item.command) ?? undefined;

  const open = (next: boolean) => {
    menu.setOpen(next);
    if (!next) setHover(null);
  };

  return (
    <>
      <button
        ref={menu.btnRef}
        className="ribbon-btn rb-has-menu rb-compact"
        title={item.label}
        disabled={busy}
        aria-haspopup="menu"
        aria-expanded={menu.open}
        onClick={() => open(!menu.open)}
      >
        {ic ? (
          <Icon name={ic} className="rb-icon" />
        ) : (
          <span className="rb-label">{item.label}</span>
        )}
        <span className="rb-caret" aria-hidden>
          ▾
        </span>
      </button>
      {menu.open && (
        <MenuPortal anchor={menu.btnRef.current} menuRef={menu.menuRef} className="table-grid-menu">
          <div className="table-grid-caption">
            {hover ? `${hover.c} × ${hover.r} Table` : "Insert Table"}
          </div>
          <div className="table-grid" onMouseLeave={() => setHover(null)}>
            {Array.from({ length: TABLE_GRID_ROWS }, (_, ri) =>
              Array.from({ length: TABLE_GRID_COLS }, (_, ci) => {
                const r = ri + 1;
                const c = ci + 1;
                const on = hover !== null && r <= hover.r && c <= hover.c;
                return (
                  <button
                    key={`${r}-${c}`}
                    className={`table-grid-cell${on ? " on" : ""}`}
                    aria-label={`${c} by ${r} table`}
                    disabled={busy}
                    onMouseEnter={() => setHover({ r, c })}
                    onFocus={() => setHover({ r, c })}
                    onClick={() => {
                      open(false);
                      onCommand(item.command, { rows: r, cols: c });
                    }}
                  />
                );
              }),
            )}
          </div>
        </MenuPortal>
      )}
    </>
  );
}

// Insert › Symbols: a curated set of common glyphs (currency, punctuation, math,
// arrows, fractions), inserted via the engine `insert.symbol {char}`.
const SYMBOLS = [
  "€", "£", "¥", "¢", "©", "®", "™", "°",
  "§", "¶", "†", "‡", "•", "…", "–", "—",
  "“", "”", "‘", "’", "«", "»", "×", "÷",
  "±", "≠", "≤", "≥", "≈", "∞", "√", "∫",
  "µ", "π", "Ω", "Σ", "∆", "→", "←", "↔",
  "½", "¼", "¾", "¹", "²", "³", "★", "✓",
];

function SymbolGridButton({
  item,
  busy,
  onCommand,
}: {
  item: RibbonItemDef;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
}) {
  const menu = useMenu();
  const ic = item.icon ?? iconForCommand(item.command) ?? undefined;
  return (
    <>
      <button
        ref={menu.btnRef}
        className="ribbon-btn rb-has-menu rb-compact"
        title={item.label}
        disabled={busy}
        aria-haspopup="menu"
        aria-expanded={menu.open}
        onClick={() => menu.setOpen(!menu.open)}
      >
        {ic ? (
          <Icon name={ic} className="rb-icon" />
        ) : (
          <span className="rb-label">{item.label}</span>
        )}
        <span className="rb-caret" aria-hidden>
          ▾
        </span>
      </button>
      {menu.open && (
        <MenuPortal anchor={menu.btnRef.current} menuRef={menu.menuRef} className="symbol-grid-menu">
          <div className="symbol-grid">
            {SYMBOLS.map((ch) => (
              <button
                key={ch}
                className="symbol-cell"
                aria-label={`Insert ${ch}`}
                disabled={busy}
                onClick={() => {
                  menu.setOpen(false);
                  onCommand(item.command, { char: ch });
                }}
              >
                {ch}
              </button>
            ))}
          </div>
        </MenuPortal>
      )}
    </>
  );
}

// Design › Page Background › Page Color: a ribbon colour-picker button. Opens the
// shared palette (PALETTE, below) and runs `design.pageColor {color: RRGGBB|null}`;
// "No Color" passes null to clear the page colour.
function PageColorButton({
  item,
  busy,
  onCommand,
}: {
  item: RibbonItemDef;
  busy: boolean;
  onCommand: (id: string, params?: unknown) => void;
}) {
  const menu = useMenu();
  const ic = item.icon ?? iconForCommand(item.command) ?? undefined;
  const pick = (color: string | null) => {
    menu.setOpen(false);
    onCommand(item.command, { color });
  };
  return (
    <>
      <button
        ref={menu.btnRef}
        className="ribbon-btn rb-has-menu rb-compact"
        title={item.label}
        disabled={busy}
        aria-haspopup="menu"
        aria-expanded={menu.open}
        onClick={() => menu.setOpen(!menu.open)}
      >
        {ic ? (
          <Icon name={ic} className="rb-icon" />
        ) : (
          <span className="rb-label">{item.label}</span>
        )}
        <span className="rb-caret" aria-hidden>
          ▾
        </span>
      </button>
      {menu.open && (
        <MenuPortal anchor={menu.btnRef.current} menuRef={menu.menuRef} className="color-menu">
          <button className="color-reset" disabled={busy} onClick={() => pick(null)}>
            No Color
          </button>
          <div className="color-grid">
            {PALETTE.map((c) => (
              <button
                key={c}
                className="color-swatch"
                style={{ background: `#${c}` }}
                aria-label={`#${c}`}
                disabled={busy}
                onClick={() => pick(c)}
              />
            ))}
          </div>
        </MenuPortal>
      )}
    </>
  );
}

const TAB_NAMES = ["Home", ...RIBBON_LAYOUT.map((t) => t.name)];

export type DialogName =
  | "font"
  | "paragraph"
  | "link"
  | "tabs"
  | "bordersShading"
  | "pageSetup"
  | "columns"
  | "lineNumbers"
  | "hyphenation"
  | "wordCount"
  | "goto"
  | "defineBullet"
  | "defineNumber"
  | "compare";
export type PaneName = "comments" | "styles" | "review" | "restrict" | "a11y" | "proofing" | "altText";

export function Ribbon({
  onCommand,
  onOpenBackstage,
  onOpenFind,
  onOpenDialog,
  onTogglePane,
  format,
  paragraph,
  styles,
  fonts,
  renderableFonts,
  cmdMeta,
  disabledCommands,
  busy,
}: {
  /** Run an engine command by id. */
  onCommand: (id: string, params?: unknown) => void;
  /** Open the File backstage (the File tab is not a ribbon panel). */
  onOpenBackstage: () => void;
  /** Open the find/replace bar (Home › Editing). */
  onOpenFind: (mode: "find" | "replace") => void;
  /** Open a modal dialog (Font, Paragraph, Link). */
  onOpenDialog: (name: DialogName) => void;
  /** Toggle a side pane (Comments). */
  onTogglePane: (name: PaneName) => void;
  /** Active formatting at the caret, for the Home toolbar's live state. */
  format?: FormatState;
  /** Active paragraph formatting at the caret, for the alignment buttons' state. */
  paragraph?: ParagraphState | null;
  /** The document's styles, for the Quick-Styles gallery. */
  styles?: StyleInfo[];
  /** Available font families from the engine catalog, for the font box. */
  fonts?: string[];
  /** The subset of `fonts` that render identically in the client engine, shown first
   *  in the font box so a WYSIWYG-live font is one click away. */
  renderableFonts?: string[];
  /** Engine command catalog (labels/shortcuts) keyed by id. */
  cmdMeta: Map<string, EngineCommand>;
  /** Ids the engine reports disabled right now, for live grey-out. */
  disabledCommands: Set<string>;
  busy: boolean;
}) {
  const enrich: RibbonEnrich = { cmdMeta, disabledCommands };
  const [activeTab, setActiveTab] = useState("Home");
  // The Table contextual tab shows only while the caret is in a table. Every
  // table.* command is gated on that, so the engine's disabled set tells us:
  // the tab's detector command is NOT disabled exactly when we're in a table.
  const inTable = !disabledCommands.has(TABLE_TAB.detect);
  const tabs = inTable ? [...TAB_NAMES, TABLE_TAB.name] : TAB_NAMES;
  const current = tabs.includes(activeTab) ? activeTab : "Home";
  const curated = current === TABLE_TAB.name ? TABLE_TAB : RIBBON_LAYOUT.find((t) => t.name === current);

  // Switch to the Table tab when the caret first enters a table (as Word does).
  const wasInTable = useRef(inTable);
  useEffect(() => {
    if (inTable && !wasInTable.current) setActiveTab(TABLE_TAB.name);
    wasInTable.current = inTable;
  }, [inTable]);

  return (
    <div className="ribbon">
      <nav className="ribbon-tabs" role="tablist" aria-label="Ribbon tabs">
        <button className="ribbon-file" onClick={onOpenBackstage} title="File">
          File
        </button>
        {tabs.map((name) => (
          <button
            key={name}
            role="tab"
            aria-selected={name === current}
            className={`${name === current ? "on" : ""}${name === TABLE_TAB.name ? " ribbon-tab-contextual" : ""}`}
            onClick={() => setActiveTab(name)}
          >
            {name}
          </button>
        ))}
      </nav>

      {current === "Home" ? (
        <FormatBar
          format={format}
          paragraph={paragraph}
          styles={styles}
          fonts={fonts}
          renderableFonts={renderableFonts}
          busy={busy}
          enrich={enrich}
          onCommand={onCommand}
          onOpenFind={onOpenFind}
          onOpenDialog={onOpenDialog}
          onTogglePane={onTogglePane}
        />
      ) : curated ? (
        <div className="ribbon-groups" role="tabpanel" aria-label={`${current} commands`}>
          {curated.groups.map((g) => (
            <div className="ribbon-group" key={g.name}>
              <div className="ribbon-buttons">
                {g.items.map((item) => (
                  <RibbonButtonView
                    key={item.command + item.label}
                    item={item}
                    busy={busy}
                    enrich={enrich}
                    onCommand={onCommand}
                    onOpenDialog={onOpenDialog}
                    onTogglePane={onTogglePane}
                  />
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
  enrich,
  onCommand,
  onOpenDialog,
  onTogglePane,
}: {
  item: RibbonItemDef;
  busy: boolean;
  enrich: RibbonEnrich;
  onCommand: (id: string, params?: unknown) => void;
  onOpenDialog: (name: DialogName) => void;
  onTogglePane: (name: PaneName) => void;
}) {
  // Unavailable = not runnable over the HTTP command surface. Two cases: the
  // static dialog/window prefixes (ui.*, file.*), and a command that the engine
  // catalog doesn't register at all (e.g. draw.inkToMath, review.blockAuthors,
  // review.translate — WordCraft ribbon entries word0 hasn't wired up). The
  // catalog check is guarded on the catalog being loaded so nothing flickers
  // disabled during the initial fetch. Dialog/pane/picker buttons branch out
  // before this is consulted, so a pane like file.accessibility still works.
  const catalogLoaded = enrich.cmdMeta.size > 0;
  const unavailable =
    isUnavailable(item.command) || (catalogLoaded && !enrich.cmdMeta.has(item.command));
  const ic = item.icon ?? iconForCommand(item.command) ?? undefined;
  const menu = useMenu();
  const { title, disabledByEngine } = enrichButton(enrich, item.command, item.label);
  // Choice/menu buttons stay clickable even if the bare command is "disabled"
  // (the real action is a parametrized variant); plain buttons honour the engine.
  const tip = unavailable ? `${item.label} — not available yet` : title;

  // A button may toggle a side pane (e.g. Comments) rather than run a command.
  if (item.pane) {
    const pane = item.pane;
    return (
      <button
        className="ribbon-btn rb-compact"
        title={item.label}
        disabled={busy}
        onClick={() => onTogglePane(pane)}
      >
        {ic ? (
          <Icon name={ic} className="rb-icon" />
        ) : (
          <span className="rb-label">{item.label}</span>
        )}
      </button>
    );
  }

  // A button may open a modal dialog (e.g. Insert Link) rather than run directly.
  if (item.dialog) {
    const dialog = item.dialog;
    return (
      <button
        className="ribbon-btn rb-compact"
        title={item.label}
        disabled={busy}
        onClick={() => onOpenDialog(dialog)}
      >
        {ic ? (
          <Icon name={ic} className="rb-icon" />
        ) : (
          <span className="rb-label">{item.label}</span>
        )}
      </button>
    );
  }

  // A button may open a special picker (e.g. the Insert Table size grid).
  if (item.picker === "tableGrid") {
    return <TableGridButton item={item} busy={busy} onCommand={onCommand} />;
  }
  if (item.picker === "symbolGrid") {
    return <SymbolGridButton item={item} busy={busy} onCommand={onCommand} />;
  }
  if (item.picker === "color") {
    return <PageColorButton item={item} busy={busy} onCommand={onCommand} />;
  }

  // A button with choices opens a menu (each choice runs the command with its
  // own params); without choices it runs the command directly.
  if (item.choices) {
    return (
      <>
        <button
          ref={menu.btnRef}
          className="ribbon-btn rb-has-menu rb-compact"
          title={tip}
          disabled={busy || unavailable}
          aria-haspopup="menu"
          aria-expanded={menu.open}
          onClick={() => menu.setOpen(!menu.open)}
        >
          {ic ? (
            <Icon name={ic} className="rb-icon" />
          ) : (
            <span className="rb-label">{item.label}</span>
          )}
          <span className="rb-caret" aria-hidden>
            ▾
          </span>
        </button>
        {menu.open && (
          <RibbonMenu
            anchor={menu.btnRef.current}
            menuRef={menu.menuRef}
            choices={item.choices}
            busy={busy}
            onPick={(params) => {
              menu.setOpen(false);
              onCommand(item.command, params);
            }}
          />
        )}
      </>
    );
  }

  return (
    <button
      className="ribbon-btn rb-compact"
      title={tip}
      disabled={busy || unavailable || disabledByEngine}
      onClick={() => onCommand(item.command)}
    >
      {ic ? (
        <Icon name={ic} className="rb-icon" />
      ) : (
        <span className="rb-label">{item.label}</span>
      )}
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


// Home › Font › Change Case (engine `format.changeCase {mode}`).
const FB_CASE: RibbonChoice[] = [
  { label: "Sentence case.", params: { mode: "sentence" } },
  { label: "lowercase", params: { mode: "lower" } },
  { label: "UPPERCASE", params: { mode: "upper" } },
  { label: "Capitalize Each Word", params: { mode: "title" } },
  { label: "tOGGLE cASE", params: { mode: "toggle" } },
];

// Home › Paragraph › Line Spacing (engine `para.lineSpacing {value}`).
const FB_LINE_SPACING: RibbonChoice[] = [
  { label: "1.0", params: { value: 1 } },
  { label: "1.15", params: { value: 1.15 } },
  { label: "1.5", params: { value: 1.5 } },
  { label: "2.0", params: { value: 2 } },
  { label: "2.5", params: { value: 2.5 } },
  { label: "3.0", params: { value: 3 } },
];

// A small icon dropdown button for the Home toolbar's choice commands.
function FbMenu({
  title,
  icon,
  glyph,
  choices,
  busy,
  onPick,
}: {
  title: string;
  icon?: string;
  glyph?: string;
  choices: RibbonChoice[];
  busy: boolean;
  onPick: (params: unknown) => void;
}) {
  const menu = useMenu();
  return (
    <>
      <button
        ref={menu.btnRef}
        className="fb-btn fb-menu-btn"
        title={title}
        aria-label={title}
        aria-haspopup="menu"
        aria-expanded={menu.open}
        disabled={busy}
        onClick={() => menu.setOpen(!menu.open)}
      >
        {icon ? <Icon name={icon} /> : <span>{glyph}</span>}
        <span className="rb-caret" aria-hidden>
          ▾
        </span>
      </button>
      {menu.open && (
        <RibbonMenu
          anchor={menu.btnRef.current}
          menuRef={menu.menuRef}
          choices={choices}
          busy={busy}
          onPick={(params) => {
            menu.setOpen(false);
            onPick(params);
          }}
        />
      )}
    </>
  );
}

// Home › Font color + highlight palette (hex, no leading #). Standard Word-ish set.
const PALETTE = [
  "000000", "404040", "808080", "A6A6A6", "D9D9D9", "FFFFFF",
  "C00000", "FF0000", "FFC000", "FFFF00", "92D050", "00B050",
  "00B0F0", "0070C0", "002060", "7030A0", "E36C09", "948A54",
];

// A font-color / highlight swatch button with a dropdown palette.
function ColorButton({
  title,
  glyph,
  underline,
  busy,
  onPick,
  resetLabel,
  resetValue,
}: {
  title: string;
  glyph: string;
  /** A colour bar drawn under the glyph (font-colour button). */
  underline?: string;
  busy: boolean;
  onPick: (color: string | null) => void;
  resetLabel: string;
  resetValue: string | null;
}) {
  const menu = useMenu();
  const pick = (c: string | null) => {
    menu.setOpen(false);
    onPick(c);
  };
  return (
    <>
      <button
        ref={menu.btnRef}
        className="fb-btn fb-menu-btn"
        title={title}
        aria-label={title}
        aria-haspopup="menu"
        aria-expanded={menu.open}
        disabled={busy}
        onClick={() => menu.setOpen(!menu.open)}
      >
        <span className="color-glyph" style={underline ? { borderBottom: `3px solid ${underline}` } : undefined}>
          {glyph}
        </span>
        <span className="rb-caret" aria-hidden>
          ▾
        </span>
      </button>
      {menu.open && (
        <MenuPortal anchor={menu.btnRef.current} menuRef={menu.menuRef} className="color-menu">
          <button className="color-reset" disabled={busy} onClick={() => pick(resetValue)}>
            {resetLabel}
          </button>
          <div className="color-grid">
            {PALETTE.map((c) => (
              <button
                key={c}
                className="color-swatch"
                style={{ background: `#${c}` }}
                aria-label={`#${c}`}
                disabled={busy}
                onClick={() => pick(c)}
              />
            ))}
          </div>
        </MenuPortal>
      )}
    </>
  );
}

// A small group dialog launcher (the arrow in a Word ribbon group's corner).
function GroupLauncher({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button className="group-launcher" title={label} aria-label={label} onClick={onClick}>
      ⌄
    </button>
  );
}

function FormatBar({
  format,
  paragraph,
  styles,
  fonts,
  renderableFonts,
  busy,
  enrich,
  onCommand,
  onOpenFind,
  onOpenDialog,
  onTogglePane,
}: {
  format?: FormatState;
  paragraph?: ParagraphState | null;
  styles?: StyleInfo[];
  fonts?: string[];
  renderableFonts?: string[];
  busy: boolean;
  enrich: RibbonEnrich;
  onCommand: (id: string, params?: unknown) => void;
  onOpenFind: (mode: "find" | "replace") => void;
  onOpenDialog: (name: DialogName) => void;
  onTogglePane: (name: PaneName) => void;
}) {
  const f = format ?? {};
  const font = typeof f.font === "string" ? f.font : "";
  const size = typeof f.size === "number" ? f.size : null;
  const styleName = typeof f.styleName === "string" ? f.styleName : "";
  // Font box: the engine catalog (fallback to a built-in list before it loads),
  // the current family kept selectable, and recently-used families shown first.
  const fontBase = fonts && fonts.length ? fonts : FB_FONTS;
  const fontFamilies = font && !fontBase.includes(font) ? [font, ...fontBase] : fontBase;
  const fontRecents = getRecentFonts().filter((r) => fontFamilies.includes(r));
  // After recents, the fonts that render live (identically) in the editor come first,
  // then the rest — so a WYSIWYG-live font is near the top, not buried in the system list.
  const renderableSet = new Set(renderableFonts ?? []);
  const afterRecents = fontFamilies.filter((n) => !fontRecents.includes(n));
  const fontRenderable = afterRecents.filter((n) => renderableSet.has(n));
  const fontRest = afterRecents.filter((n) => !renderableSet.has(n));
  const applyFont = (name: string) => {
    if (!name) return;
    addRecentFont(name);
    onCommand("format.font", { name });
  };
  // Quick-Styles gallery: the document's gallery members (paragraph + linked),
  // falling back to a small built-in set before the catalog loads.
  const quickStyles = (styles ?? []).filter((s) => s.quick && s.kind !== "numbering");
  const galleryStyles = quickStyles.length
    ? quickStyles.map((s) => s.name)
    : ["Normal", "Heading 1", "Heading 2", "Title"];
  const align = paragraph?.align ?? null;

  const face = (id: string, glyph: string, style?: React.CSSProperties) => {
    const ic = iconForCommand(id);
    return ic ? <Icon name={ic} /> : <span style={style}>{glyph}</span>;
  };

  const toggle = (on: boolean | undefined, id: string, label: string, glyph: string, style?: React.CSSProperties) => {
    const { title, disabledByEngine } = enrichButton(enrich, id, label);
    return (
      <button
        className={`fb-btn fb-toggle${on ? " active" : ""}`}
        title={title}
        aria-label={label}
        aria-pressed={!!on}
        disabled={busy || disabledByEngine}
        onClick={() => onCommand(id)}
      >
        {face(id, glyph, style)}
      </button>
    );
  };

  const action = (id: string, label: string, glyph: string) => {
    const { title, disabledByEngine } = enrichButton(enrich, id, label);
    return (
      <button
        className="fb-btn"
        title={title}
        aria-label={label}
        disabled={busy || disabledByEngine}
        onClick={() => onCommand(id)}
      >
        {face(id, glyph)}
      </button>
    );
  };

  const big = (id: string, label: string) => {
    const { title, disabledByEngine } = enrichButton(enrich, id, label);
    return (
      <button
        className="ribbon-btn has-icon"
        title={title}
        disabled={busy || disabledByEngine}
        onClick={() => onCommand(id)}
      >
        <Icon name={iconForCommand(id) ?? "paste"} className="rb-icon" />
        <span className="rb-label">{label}</span>
      </button>
    );
  };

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
              value={fontFamilies.includes(font) ? font : ""}
              disabled={busy}
              onChange={(e) => applyFont(e.target.value)}
            >
              <option value="" disabled>
                {font || "Font"}
              </option>
              {fontRecents.length > 0 && (
                <optgroup label="Recent">
                  {fontRecents.map((n) => (
                    <option key={`r-${n}`} value={n}>
                      {n}
                    </option>
                  ))}
                </optgroup>
              )}
              {fontRenderable.length > 0 && (
                <optgroup label="Renders live">
                  {fontRenderable.map((n) => (
                    <option key={`live-${n}`} value={n}>
                      {n}
                    </option>
                  ))}
                </optgroup>
              )}
              <optgroup label={fontRenderable.length > 0 ? "Other fonts" : "All fonts"}>
                {fontRest.map((n) => (
                  <option key={n} value={n}>
                    {n}
                  </option>
                ))}
              </optgroup>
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
            <FbMenu
              title="Change Case"
              icon={iconForCommand("format.changeCase") ?? undefined}
              glyph="Aa"
              choices={FB_CASE}
              busy={busy}
              onPick={(params) => onCommand("format.changeCase", params)}
            />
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
            <ColorButton
              title="Font Color"
              glyph="A"
              underline="#C00000"
              busy={busy}
              onPick={(c) => onCommand("format.color", { color: c })}
              resetLabel="Automatic"
              resetValue="auto"
            />
            <ColorButton
              title="Text Highlight Color"
              glyph="▉"
              busy={busy}
              onPick={(c) => onCommand("format.highlight", { color: c })}
              resetLabel="No color"
              resetValue={null}
            />
          </div>
        </div>
        <div className="ribbon-group-name">
          Font
          <GroupLauncher label="Font dialog" onClick={() => onOpenDialog("font")} />
        </div>
      </div>

      <div className="ribbon-group">
        <div className="fb-rows">
          <div className="fb-row">
            {action("para.bullets", "Bullets", "•")}
            {action("para.numbering", "Numbering", "1.")}
            <button
              className="fb-btn"
              title="Define New Bullet"
              aria-label="Define New Bullet"
              disabled={busy}
              onClick={() => onOpenDialog("defineBullet")}
            >
              <span>•+</span>
            </button>
            <button
              className="fb-btn"
              title="Define New Number Format"
              aria-label="Define New Number Format"
              disabled={busy}
              onClick={() => onOpenDialog("defineNumber")}
            >
              <span>1+</span>
            </button>
          </div>
          <div className="fb-row">
            {toggle(align === "left", "para.alignLeft", "Align left", "⬅")}
            {toggle(align === "center", "para.alignCenter", "Center", "⬌")}
            {toggle(align === "right", "para.alignRight", "Align right", "➡")}
            {toggle(align === "justify" || align === "distribute", "para.justify", "Justify", "☰")}
            <FbMenu
              title="Line and Paragraph Spacing"
              icon={iconForCommand("para.lineSpacing") ?? undefined}
              glyph="↕"
              choices={FB_LINE_SPACING}
              busy={busy}
              onPick={(params) => onCommand("para.lineSpacing", params)}
            />
            <button
              className="fb-btn"
              title="Borders and Shading"
              aria-label="Borders and Shading"
              disabled={busy}
              onClick={() => onOpenDialog("bordersShading")}
            >
              {iconForCommand("borders") ? <Icon name="borders" /> : <span>▦</span>}
            </button>
            <button
              className="fb-btn"
              title="Tabs"
              aria-label="Tabs"
              disabled={busy}
              onClick={() => onOpenDialog("tabs")}
            >
              <span>↹</span>
            </button>
          </div>
        </div>
        <div className="ribbon-group-name">
          Paragraph
          <GroupLauncher label="Paragraph dialog" onClick={() => onOpenDialog("paragraph")} />
        </div>
      </div>

      <div className="ribbon-group">
        <div className="fb-styles">
          {galleryStyles.map((s) => (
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
        <div className="ribbon-group-name">
          Styles
          <GroupLauncher label="Styles pane" onClick={() => onTogglePane("styles")} />
        </div>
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
            <button className="fb-btn" title="Go To (F5)" aria-label="Go To" disabled={busy} onClick={() => onOpenDialog("goto")}>
              <span>→|</span>
            </button>
            {action("select.all", "Select all", "▣")}
          </div>
        </div>
        <div className="ribbon-group-name">Editing</div>
      </div>
    </div>
  );
}
