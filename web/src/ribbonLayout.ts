// Curated ribbon layout, translated from WordCraft's hand-authored ribbon
// (storytold/wordcraft, crates/ui-egui/src/ribbon/*.rs): each tab's real groups
// and buttons, with the engine command and WordCraft icon for each. This drives
// the ribbon for the standard tabs so the tab/group/button structure matches
// WordCraft; the Home tab keeps its own live formatting toolbar (FormatBar).
//
// A button runs its `command` via the engine. Commands that open a dialog or need
// a real window (`ui.*`, `file.*`) aren't available over the HTTP command surface
// yet, so the renderer shows them disabled. `icon` defaults to the command's icon.

/** One entry in a button's dropdown menu: a label and the params to run the
 *  item's command with (e.g. Orientation → Portrait = `{ value: "portrait" }`). */
export type RibbonChoice = { label: string; params: unknown; icon?: string };

export type RibbonItemDef = {
  label: string;
  command: string;
  icon?: string;
  /** Big (icon-over-label) button; else a small icon button. */
  big?: boolean;
  /** When set, the button opens a menu of these choices instead of running the
   *  command with no params; each choice runs `command` with its own params. */
  choices?: RibbonChoice[];
  /** When set, the button opens a special picker instead of running directly.
   *  `tableGrid` = the Word-style hover grid that runs `command` with
   *  `{ rows, cols }`. `symbolGrid` = a grid of glyphs that runs `command` with
   *  `{ char }`. `color` = a colour palette that runs `command` with
   *  `{ color: "RRGGBB" | null }` ("No Color" clears it). */
  picker?: "tableGrid" | "symbolGrid" | "color";
  /** When set, the button opens a modal dialog instead of running its command. */
  dialog?:
    | "link"
    | "pageSetup"
    | "columns"
    | "lineNumbers"
    | "hyphenation"
    | "wordCount"
    | "goto"
    | "compare";
  /** When set, the button toggles a side pane instead of running its command. */
  pane?: "comments" | "review" | "restrict" | "a11y" | "proofing" | "altText";
};

export type RibbonGroupDef = { name: string; items: RibbonItemDef[] };
export type RibbonTabDef = { name: string; groups: RibbonGroupDef[] };

export const RIBBON_LAYOUT: RibbonTabDef[] = [
  {
    name: "Insert",
    groups: [
      {
        name: "Pages",
        items: [
          { label: "Cover Page", command: "insert.coverPage", icon: "coverPage", big: true },
          { label: "Blank Page", command: "insert.blankPage", icon: "blankPage" },
          { label: "Page Break", command: "insert.pageBreak", icon: "pageBreak" },
        ],
      },
      {
        name: "Tables",
        items: [{ label: "Table", command: "insert.table", icon: "table", big: true, picker: "tableGrid" }],
      },
      {
        name: "Illustrations",
        items: [
          { label: "Pictures", command: "insert.picture", icon: "picture", big: true },
          {
            label: "Shapes",
            command: "insert.shape",
            icon: "shapes",
            big: true,
            choices: [
              { label: "Rectangle", params: { kind: "rectangle" } },
              { label: "Rounded Rectangle", params: { kind: "roundedRectangle" } },
              { label: "Ellipse", params: { kind: "ellipse" } },
              { label: "Triangle", params: { kind: "triangle" } },
              { label: "Diamond", params: { kind: "diamond" } },
              { label: "Line", params: { kind: "line" } },
              { label: "Arrow", params: { kind: "arrow" } },
              { label: "Star", params: { kind: "star" } },
              { label: "Heart", params: { kind: "heart" } },
              { label: "Straight Connector", params: { kind: "straightConnector" } },
              { label: "Elbow Connector", params: { kind: "elbowConnector" } },
              { label: "Curved Connector", params: { kind: "curvedConnector" } },
            ],
          },
          { label: "Drawing Canvas", command: "insert.canvas", icon: "canvas" },
        ],
      },
      {
        name: "Links",
        items: [
          { label: "Link", command: "insert.link", icon: "link", dialog: "link" },
          { label: "Bookmark", command: "ui.dialog", icon: "bookmark" },
          { label: "Cross-reference", command: "insert.crossReference", icon: "crossRef" },
        ],
      },
      {
        name: "Comments",
        items: [{ label: "Comment", command: "review.newComment", icon: "newComment", big: true }],
      },
      {
        name: "Header & Footer",
        items: [
          { label: "Header", command: "insert.header", icon: "header", big: true },
          { label: "Footer", command: "insert.footer", icon: "footer", big: true },
          { label: "Page Number", command: "insert.pageNumber", icon: "pageNumber", big: true },
        ],
      },
      {
        name: "Text",
        items: [
          { label: "Text Box", command: "insert.textBox", icon: "textBox", big: true },
          { label: "Quick Parts", command: "insert.quickParts", icon: "quickParts" },
          { label: "Drop Cap", command: "insert.dropCap", icon: "dropCap" },
        ],
      },
      {
        name: "Symbols",
        items: [{ label: "Symbol", command: "insert.symbol", icon: "symbol", big: true, picker: "symbolGrid" }],
      },
    ],
  },
  {
    name: "Draw",
    groups: [
      {
        name: "Drawing Tools",
        items: [
          { label: "Add Pen", command: "draw.addPen", icon: "addPen", big: true },
          { label: "Remove Pen", command: "draw.removePen", icon: "removePen" },
        ],
      },
      {
        name: "Convert",
        items: [
          { label: "Ink to Shape", command: "draw.inkToShape", icon: "inkToShape", big: true },
          { label: "Ink to Math", command: "draw.inkToMath", icon: "inkToMath", big: true },
        ],
      },
      {
        name: "Insert",
        items: [{ label: "Drawing Canvas", command: "insert.canvas", icon: "canvas", big: true }],
      },
      {
        name: "Replay",
        items: [{ label: "Ink Replay", command: "draw.replay", icon: "replay", big: true }],
      },
    ],
  },
  {
    name: "Design",
    groups: [
      {
        name: "Themes",
        items: [
          {
            label: "Themes",
            command: "design.theme",
            icon: "themes",
            big: true,
            // Built-in theme names from the engine (`design.themes`).
            choices: [
              { label: "Craft", params: { name: "Craft" } },
              { label: "Studio", params: { name: "Studio" } },
              { label: "Gallery", params: { name: "Gallery" } },
              { label: "Atelier", params: { name: "Atelier" } },
              { label: "Darkroom", params: { name: "Darkroom" } },
              { label: "Sketchbook", params: { name: "Sketchbook" } },
            ],
          },
        ],
      },
      {
        name: "Document Formatting",
        items: [
          {
            label: "Colors",
            command: "design.themeColors",
            icon: "colors",
            // A theme's colour scheme, keyed by the same theme names.
            choices: [
              { label: "Craft", params: { name: "Craft" } },
              { label: "Studio", params: { name: "Studio" } },
              { label: "Gallery", params: { name: "Gallery" } },
              { label: "Atelier", params: { name: "Atelier" } },
              { label: "Darkroom", params: { name: "Darkroom" } },
              { label: "Sketchbook", params: { name: "Sketchbook" } },
            ],
          },
          {
            label: "Fonts",
            command: "design.themeFonts",
            icon: "fonts",
            // Heading/body font pairings (engine `design.themeFonts {heading, body}`).
            choices: [
              { label: "Aptos", params: { heading: "Aptos", body: "Aptos" } },
              { label: "Calibri", params: { heading: "Calibri", body: "Calibri" } },
              { label: "Cambria", params: { heading: "Cambria", body: "Cambria" } },
              { label: "Georgia", params: { heading: "Georgia", body: "Georgia" } },
              { label: "Arial", params: { heading: "Arial", body: "Arial" } },
              { label: "Times New Roman", params: { heading: "Times New Roman", body: "Times New Roman" } },
              { label: "Cambria / Calibri", params: { heading: "Cambria", body: "Calibri" } },
              { label: "Georgia / Verdana", params: { heading: "Georgia", body: "Verdana" } },
            ],
          },
          {
            label: "Paragraph Spacing",
            command: "design.paragraphSpacing",
            icon: "paraSpacing",
            choices: [
              { label: "Default", params: { value: "default" } },
              { label: "No Paragraph Space", params: { value: "none" } },
              { label: "Compact", params: { value: "compact" } },
              { label: "Tight", params: { value: "tight" } },
              { label: "Open", params: { value: "open" } },
              { label: "Relaxed", params: { value: "relaxed" } },
              { label: "Double", params: { value: "double" } },
            ],
          },
          { label: "Effects", command: "design.effects", icon: "effectsDesign" },
        ],
      },
      {
        name: "Page Background",
        items: [
          { label: "Watermark", command: "design.watermark", icon: "watermark", big: true },
          { label: "Page Color", command: "design.pageColor", icon: "pageColor", big: true, picker: "color" },
          { label: "Page Borders", command: "design.pageBorders", icon: "pageBorders", big: true },
        ],
      },
    ],
  },
  {
    name: "Layout",
    groups: [
      {
        name: "Page Setup",
        items: [
          {
            label: "Margins",
            command: "layout.margins",
            icon: "margins",
            big: true,
            choices: [
              { label: "Normal", params: { preset: "normal" } },
              { label: "Narrow", params: { preset: "narrow" } },
              { label: "Moderate", params: { preset: "moderate" } },
              { label: "Wide", params: { preset: "wide" } },
              { label: "Mirrored", params: { preset: "mirrored" } },
            ],
          },
          {
            label: "Orientation",
            command: "layout.orientation",
            icon: "orientation",
            big: true,
            choices: [
              { label: "Portrait", params: { value: "portrait" } },
              { label: "Landscape", params: { value: "landscape" } },
            ],
          },
          {
            label: "Columns",
            command: "layout.columns",
            icon: "columns",
            big: true,
            choices: [
              { label: "One", params: { count: 1 } },
              { label: "Two", params: { count: 2 } },
              { label: "Three", params: { count: 3 } },
            ],
          },
          { label: "Page Setup", command: "layout.margins", icon: "margins", dialog: "pageSetup" },
          { label: "More Columns", command: "layout.columns", icon: "columns", dialog: "columns" },
          {
            label: "Breaks",
            command: "layout.break",
            icon: "breaks",
            choices: [
              { label: "Page", params: { kind: "page" } },
              { label: "Column", params: { kind: "column" } },
              { label: "Text Wrapping", params: { kind: "textWrapping" } },
              { label: "Next Page (Section)", params: { kind: "nextPage" } },
              { label: "Continuous (Section)", params: { kind: "continuous" } },
              { label: "Even Page (Section)", params: { kind: "evenPage" } },
              { label: "Odd Page (Section)", params: { kind: "oddPage" } },
            ],
          },
          { label: "Line Numbers", command: "layout.lineNumbers", icon: "lineNumbers", dialog: "lineNumbers" },
          { label: "Hyphenation", command: "layout.hyphenation", icon: "hyphenation", dialog: "hyphenation" },
        ],
      },
      {
        name: "Arrange",
        items: [
          { label: "Position", command: "arrange.position", icon: "position" },
          { label: "Bring Forward", command: "arrange.bringForward", icon: "bringForward" },
          { label: "Send Backward", command: "arrange.sendBackward", icon: "sendBackward" },
          { label: "Selection Pane", command: "arrange.selectionPane", icon: "selectionPane" },
        ],
      },
    ],
  },
  {
    name: "References",
    groups: [
      {
        name: "Table of Contents",
        items: [
          { label: "Table of Contents", command: "references.toc", icon: "toc", big: true },
          { label: "Update Table", command: "references.updateToc", icon: "updateTable" },
        ],
      },
      {
        name: "Footnotes",
        items: [{ label: "Insert Footnote", command: "references.footnote", icon: "footnote", big: true }],
      },
      {
        name: "Citations & Bibliography",
        items: [
          { label: "Insert Citation", command: "references.citation", icon: "citation", big: true },
          { label: "Manage Sources", command: "references.sources", icon: "sources" },
          { label: "Bibliography", command: "references.bibliography", icon: "bibliography" },
        ],
      },
      {
        name: "Captions",
        items: [{ label: "Insert Caption", command: "references.caption", icon: "caption", big: true }],
      },
      {
        name: "Index",
        items: [{ label: "Mark Entry", command: "references.markEntry", icon: "markEntry", big: true }],
      },
    ],
  },
  {
    name: "Mailings",
    groups: [
      {
        name: "Start Mail Merge",
        items: [
          {
            label: "Start Mail Merge",
            command: "mailings.start",
            icon: "mailMerge",
            big: true,
            choices: [
              { label: "Letters", params: { kind: "letters" } },
              { label: "Email Messages", params: { kind: "emails" } },
              { label: "Envelopes", params: { kind: "envelopes" } },
              { label: "Labels", params: { kind: "labels" } },
              { label: "Directory", params: { kind: "directory" } },
              { label: "Normal Word Document", params: { kind: "normal" } },
            ],
          },
          { label: "Edit Recipient List", command: "mailings.editRecipients", icon: "editRecipients", big: true },
        ],
      },
      {
        name: "Write & Insert Fields",
        items: [
          { label: "Rules", command: "mailings.rules", icon: "rules" },
          { label: "Match Fields", command: "mailings.matchFields", icon: "matchFields" },
        ],
      },
      {
        name: "Preview Results",
        items: [
          { label: "Preview Results", command: "mailings.preview", icon: "preview", big: true },
          { label: "Find Recipient", command: "mailings.findRecipient", icon: "find" },
          { label: "Check for Errors", command: "mailings.checkErrors", icon: "checkErrors" },
        ],
      },
      {
        name: "Finish",
        items: [{ label: "Finish & Merge", command: "mailings.finish", icon: "finish", big: true }],
      },
    ],
  },
  {
    name: "Review",
    groups: [
      {
        name: "Proofing",
        items: [
          { label: "Spelling & Grammar", command: "review.spelling", icon: "spelling", big: true, pane: "proofing" },
          { label: "Thesaurus", command: "review.thesaurus", icon: "thesaurus" },
          { label: "Word Count", command: "review.wordCount", icon: "wordCount", dialog: "wordCount" },
          { label: "Check Accessibility", command: "file.accessibility", icon: "accessibility", pane: "a11y" },
          { label: "Alt Text", command: "view.altTextPane", icon: "accessibility", pane: "altText" },
        ],
      },
      {
        name: "Speech",
        items: [{ label: "Read Aloud", command: "review.readAloud", icon: "readAloud", big: true }],
      },
      {
        name: "Language",
        items: [{ label: "Translate", command: "review.translate", icon: "translate", big: true }],
      },
      {
        name: "Comments",
        items: [
          { label: "New Comment", command: "review.newComment", icon: "newComment", big: true },
          { label: "Delete", command: "review.deleteComment", icon: "deleteComment" },
          { label: "Previous", command: "review.previousComment", icon: "prevComment" },
          { label: "Next", command: "review.nextComment", icon: "nextComment" },
          { label: "Show Comments", command: "view.commentsPane", icon: "showComments", pane: "comments" },
        ],
      },
      {
        name: "Tracking",
        items: [
          { label: "Track Changes", command: "review.trackChanges", icon: "trackChanges", big: true },
          { label: "Reviewing Pane", command: "review.changes", icon: "reviewingPane", pane: "review" },
        ],
      },
      {
        name: "Changes",
        items: [
          { label: "Accept", command: "review.acceptAndNext", icon: "accept", big: true },
          { label: "Reject", command: "review.rejectAndNext", icon: "reject", big: true },
          { label: "Previous", command: "review.previousChange", icon: "prevChange" },
          { label: "Next", command: "review.nextChange", icon: "nextChange" },
        ],
      },
      {
        name: "Compare",
        items: [
          { label: "Compare", command: "review.compare", icon: "compare", big: true, dialog: "compare" },
          { label: "Combine", command: "review.combine", icon: "compare", dialog: "compare" },
        ],
      },
      {
        name: "Protect",
        items: [
          { label: "Block Authors", command: "review.blockAuthors", icon: "blockAuthors" },
          { label: "Restrict Editing", command: "review.restrict", icon: "restrict", pane: "restrict" },
        ],
      },
    ],
  },
  {
    name: "View",
    groups: [
      {
        name: "Views",
        items: [
          { label: "Read Mode", command: "view.readMode", icon: "readMode", big: true },
          { label: "Print Layout", command: "view.printLayout", icon: "printLayout", big: true },
          { label: "Web Layout", command: "view.webLayout", icon: "webLayout", big: true },
          { label: "Outline", command: "view.outline", icon: "outline" },
          { label: "Draft", command: "view.draft", icon: "draft" },
        ],
      },
      {
        name: "Immersive",
        items: [
          { label: "Focus", command: "view.focus", icon: "focus", big: true },
          { label: "Immersive Reader", command: "view.immersive", icon: "immersive", big: true },
        ],
      },
      {
        name: "Page Movement",
        items: [
          { label: "Vertical", command: "view.vertical", icon: "vertical" },
          { label: "Side to Side", command: "view.sideToSide", icon: "sideToSide" },
        ],
      },
      {
        name: "Zoom",
        items: [
          { label: "100%", command: "view.zoom100", icon: "zoom100" },
          { label: "Zoom In", command: "view.zoomIn", icon: "zoomIn" },
          { label: "Zoom Out", command: "view.zoomOut", icon: "zoomOut" },
          { label: "One Page", command: "view.onePage", icon: "onePage" },
          { label: "Page Width", command: "view.pageWidth", icon: "pageWidth" },
        ],
      },
      {
        name: "Window",
        items: [
          { label: "New Window", command: "view.newWindow", icon: "newWindow" },
          { label: "Split", command: "view.split", icon: "split" },
          { label: "Full Screen", command: "view.fullScreen", icon: "fullScreen" },
        ],
      },
    ],
  },
];

/** A contextual tab shown only when the selection is in the relevant object.
 *  `detect` is a command id that the engine enables only in that context (every
 *  `table.*` command is gated on being in a table), so the ribbon can show the
 *  tab when that command is NOT in the disabled set. */
export type ContextualTabDef = RibbonTabDef & { detect: string };

/** Table Tools — shown when the caret is in a table. All commands here are
 *  parameter-less (they act on the caret's table/cell), so a plain click works. */
export const TABLE_TAB: ContextualTabDef = {
  name: "Table",
  detect: "table.insertRowBelow",
  groups: [
    {
      name: "Rows & Columns",
      items: [
        { label: "Insert Above", command: "table.insertRowAbove", icon: "insertRowAbove", big: true },
        { label: "Insert Below", command: "table.insertRowBelow", icon: "insertRowBelow", big: true },
        { label: "Insert Left", command: "table.insertColumnLeft", icon: "insertColumnLeft", big: true },
        { label: "Insert Right", command: "table.insertColumnRight", icon: "insertColumnRight", big: true },
        { label: "Delete Rows", command: "table.deleteRow", icon: "deleteRow", big: true },
        { label: "Delete Columns", command: "table.deleteColumn", icon: "deleteColumn", big: true },
      ],
    },
    {
      name: "Merge",
      items: [
        { label: "Merge Cells", command: "table.merge", icon: "mergeCells", big: true },
        { label: "Split Cells", command: "table.split", icon: "splitCells", big: true },
        { label: "Split Table", command: "table.splitTable", icon: "splitTable", big: true },
      ],
    },
    {
      name: "Cell Size",
      items: [
        { label: "Distribute Rows", command: "table.distributeRows", icon: "distributeRows", big: true },
        { label: "Distribute Columns", command: "table.distributeColumns", icon: "distributeColumns", big: true },
      ],
    },
    {
      name: "Data",
      items: [
        { label: "Formula", command: "table.formula", icon: "formula", big: true },
        { label: "Convert to Text", command: "table.toText", icon: "convertToText", big: true },
      ],
    },
    {
      name: "Table",
      items: [
        { label: "Select Table", command: "table.selectTable", icon: "selectTable", big: true },
        { label: "Delete Table", command: "table.deleteTable", icon: "deleteTable", big: true },
      ],
    },
  ],
};

/** True for commands not available over the HTTP command surface (dialogs,
 *  window ops) — the renderer shows these disabled. */
export function isUnavailable(command: string): boolean {
  return command.startsWith("ui.") || command.startsWith("file.");
}
