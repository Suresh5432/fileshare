// Saving a decrypted file: straight to disk where the browser allows it, otherwise
// gathered by the browser and handed to its downloads.
import { LinkError } from "./sharely-link-core.js";

/// Without a save dialog the file is gathered in pieces, each as a response body.
/// Chrome and Firefox move those to disk as they grow, and WebKit copies a body when
/// it ends, so the pieces keep that copy small. An array of chunks would hold the
/// whole file in the page's memory.
const PIECE_SIZE = 256 * 1024 * 1024;

function newPiece() {
  const { readable, writable } = new TransformStream();
  const writer = writable.getWriter();
  const blob = new Response(readable).blob();
  blob.catch(() => {});
  // When the disk is full, Firefox fails the body and may leave writes waiting. Its
  // error is an AbortError, which would pass for the user cancelling the save.
  const stored = (work) => Promise.race([work, blob.then(() => work)]).catch(() => {
    throw new LinkError("The browser could not store the file. Check that this device has enough free space.");
  });
  return {
    size: 0,
    write: (bytes) => stored(writer.write(bytes)),
    end: async () => {
      await stored(writer.close());
      return stored(blob);
    },
    // Not awaited: after a failure Firefox never finishes it.
    abort: () => { writer.abort().catch(() => {}); },
  };
}

/// Up to this size a received file goes to the downloads without a dialog. A larger one is
/// better written straight to its place: gathered first, it takes up the disk twice.
const ASK_ABOVE = 1024 * 1024 * 1024;

/// Open a place for a file someone sent, which was already accepted.
export const openReceived = (name, size) => openSink(name, document, size > ASK_ABOVE ? window : null);

/// `finish` resolves to whether the file is known to be on disk. A browser does not
/// report what became of a download, so that route resolves to false.
export async function openSink(name, doc = document, win = globalThis.window) {
  if (typeof win?.showSaveFilePicker === "function") {
    try {
      const handle = await win.showSaveFilePicker({ suggestedName: name });
      const writable = await handle.createWritable();
      return {
        write: (bytes) => writable.write(bytes),
        finish: async () => {
          await writable.close();
          return true;
        },
        abort: () => writable.abort(),
      };
    } catch (error) {
      if (error?.name === "AbortError") throw error;
      // Fall through to the Blob path (for example, inside a sandboxed frame).
    }
  }
  const pieces = [];
  let piece = null;
  return {
    write: async (bytes) => {
      piece ??= newPiece();
      await piece.write(bytes);
      piece.size += bytes.length;
      if (piece.size >= PIECE_SIZE) {
        pieces.push(await piece.end());
        piece = null;
      }
    },
    finish: async () => {
      if (piece) pieces.push(await piece.end());
      const url = URL.createObjectURL(new Blob(pieces, { type: "application/octet-stream" }));
      const anchor = doc.createElement("a");
      anchor.href = url;
      anchor.download = name;
      doc.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      return false;
    },
    abort: () => {
      pieces.length = 0;
      piece?.abort();
    },
  };
}
