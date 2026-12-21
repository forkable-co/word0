// Local-file open/save via the File System Access API (Chromium-family).
//
// ADR 0001, local store — first increment: open a document from disk (remembering
// a handle) and save back to that file in place (or Save As to a new file). The
// document is still edited through the server for now; a later step makes editing
// fully client-side (the WASM engine as authority) so local files need no server
// at all. Where the API is unavailable (e.g. Firefox/Safari), callers fall back
// to the ordinary download link.

type PickerAcceptType = { description?: string; accept: Record<string, string[]> };
interface SaveFilePickerOptions {
  suggestedName?: string;
  types?: PickerAcceptType[];
}
interface OpenFilePickerOptions {
  multiple?: boolean;
  types?: PickerAcceptType[];
}
// The parts of the API we use; not every TS lib.dom declares the pickers.
type FsWindow = typeof window & {
  showOpenFilePicker?: (o?: OpenFilePickerOptions) => Promise<FileSystemFileHandle[]>;
  showSaveFilePicker?: (o?: SaveFilePickerOptions) => Promise<FileSystemFileHandle>;
};

const DOC_TYPES: PickerAcceptType[] = [
  {
    description: "Documents",
    accept: {
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document": [".docx"],
      "text/markdown": [".md", ".markdown"],
      "text/plain": [".txt"],
      "application/rtf": [".rtf"],
      "application/vnd.oasis.opendocument.text": [".odt"],
      "text/html": [".html", ".htm"],
    },
  },
];

/** Whether the File System Access save/open pickers are available. */
export function supportsFileSystemAccess(): boolean {
  return typeof window !== "undefined" && "showSaveFilePicker" in window;
}

/** Prompt for a local document; returns the chosen File plus a handle to write
 *  back to, or null if the user cancelled or the API is unavailable. */
export async function openLocalFile(): Promise<
  { file: File; handle: FileSystemFileHandle } | null
> {
  const w = window as FsWindow;
  if (!w.showOpenFilePicker) return null;
  try {
    const [handle] = await w.showOpenFilePicker({ multiple: false, types: DOC_TYPES });
    const file = await handle.getFile();
    return { file, handle };
  } catch {
    return null; // the user dismissed the picker
  }
}

/** Overwrite a previously-opened file in place. Returns whether it succeeded. */
export async function writeToHandle(handle: FileSystemFileHandle, bytes: Blob): Promise<boolean> {
  try {
    const writable = await handle.createWritable();
    await writable.write(bytes);
    await writable.close();
    return true;
  } catch {
    return false;
  }
}

/** Prompt for a save location and write there; returns the new handle, or null
 *  if cancelled/unavailable. */
export async function saveAs(
  suggestedName: string,
  bytes: Blob,
): Promise<FileSystemFileHandle | null> {
  const w = window as FsWindow;
  if (!w.showSaveFilePicker) return null;
  try {
    const handle = await w.showSaveFilePicker({ suggestedName, types: DOC_TYPES });
    const writable = await handle.createWritable();
    await writable.write(bytes);
    await writable.close();
    return handle;
  } catch {
    return null; // the user dismissed the picker
  }
}
