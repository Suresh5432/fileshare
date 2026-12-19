import {
  LinkError,
  decryptLink,
  formatBytes,
  loadCrypto,
  parseLink,
} from "/l/assets/sharely-link-core.js";

const $ = (id) => document.getElementById(id);

function showError(message) {
  $("status").textContent = message;
  $("status").classList.add("error");
}

async function openSink(name) {
  // Stream straight to disk where the browser allows it; otherwise collect in a Blob.
  if (typeof window.showSaveFilePicker === "function") {
    try {
      const handle = await window.showSaveFilePicker({ suggestedName: name });
      const writable = await handle.createWritable();
      return {
        write: (bytes) => writable.write(bytes),
        finish: () => writable.close(),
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
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = name;
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    },
    abort: () => {
      parts.length = 0;
    },
  };
}

async function main() {
  let link;
  try {
    link = parseLink(location.pathname, location.hash);
  } catch (error) {
    $("meta").textContent = "";
    showError(error instanceof LinkError ? error.message : "This link is not valid.");
    return;
  }
  $("name").textContent = link.name;
  document.title = `${link.name} · Sharely`;

  const response = await fetch(`/v1/public/links/${link.linkId}`, { cache: "no-store" });
  if (!response.ok) {
    $("meta").textContent = "";
    showError("This link has expired, was removed, or has reached its download limit.");
    return;
  }
  const meta = await response.json();
  const expires = new Date(meta.expires_at);
  $("meta").textContent = `${formatBytes(meta.size_bytes)} · available until ${
    Number.isNaN(expires.getTime()) ? meta.expires_at : expires.toLocaleDateString()
  }`;

  const button = $("download");
  button.hidden = false;
  button.addEventListener("click", async () => {
    button.disabled = true;
    $("status").classList.remove("error");
    $("status").textContent = "Preparing…";
    let sink;
    try {
      const crypto = await loadCrypto(
        await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer(),
      );
      $("progress").hidden = false;
      // Ask where to save only once the first chunk has decrypted, so a damaged
      // link fails before the save dialog.
      const target = async () => {
        sink ??= await openSink(link.name);
        return sink;
      };
      await decryptLink({
        crypto,
        link,
        meta,
        fetchChunk: async (index) => {
          const chunk = await fetch(`/v1/public/links/${link.linkId}/chunks/${index}`, {
            cache: "no-store",
          });
          if (!chunk.ok) throw new LinkError("The download was interrupted. Try again.");
          return new Uint8Array(await chunk.arrayBuffer());
        },
        write: async (bytes) => (await target()).write(bytes),
        onProgress: (done, total) => {
          $("bar").style.width = `${Math.round((done / total) * 100)}%`;
          $("status").textContent = `Decrypting… ${done} of ${total}`;
        },
      });
      await (await target()).finish();
      $("bar").style.width = "100%";
      $("status").textContent = "Done. The file was decrypted on this device.";
    } catch (error) {
      await sink?.abort?.();
      if (error?.name === "AbortError") {
        $("status").textContent = "";
      } else {
        showError(error instanceof LinkError ? error.message : "The download failed. Try again.");
      }
      button.disabled = false;
    }
  });
}

main().catch(() => showError("Something went wrong loading this link."));
