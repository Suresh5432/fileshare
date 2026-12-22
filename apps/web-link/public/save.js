// Saving a decrypted file: straight to disk where the browser allows it, otherwise
// collected in memory and handed to the browser's downloads.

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
  const parts = [];
  return {
    write: (bytes) => {
      parts.push(bytes);
    },
    finish: () => {
      const url = URL.createObjectURL(new Blob(parts, { type: "application/octet-stream" }));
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
      parts.length = 0;
    },
  };
}
