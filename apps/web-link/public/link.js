import { openSink } from "./save.js";
import * as linkCore from "./sharely-link-core.js";

const $ = (id, doc = document) => doc.getElementById(id);

export class DownloadInterruptedError extends Error {
  constructor() {
    super("The download was interrupted. Try again.");
    this.name = "DownloadInterruptedError";
  }
}

export async function initLinkPage({ doc = document, win = globalThis.window, fetcher = fetch, core = linkCore, loc = location } = {}) {
  const $id = (id) => $(id, doc);
  const show = (message) => {
    const card = doc.querySelector(".card");
    card.classList.add("is-error");
    $id("state-icon").textContent = "!";
    $id("status").textContent = message;
    $id("status").classList.add("error");
  };
  let link;
  try {
    link = core.parseLink(loc.pathname, loc.hash);
  } catch (error) {
    $id("meta").textContent = "";
    show(error instanceof core.LinkError ? error.message : "This link is not valid.");
    return;
  }
  $id("name").textContent = link.name;
  doc.title = `${link.name} · Sharely`;

  const response = await fetcher(`/v1/public/links/${link.linkId}`, { cache: "no-store" });
  if (!response.ok) {
    $id("meta").textContent = "";
    $id("name").textContent = "Link unavailable";
    $id("download").hidden = true;
    $id("note").hidden = true;
    show("This link has expired, was removed, or has reached its download limit.");
    return;
  }
  const meta = await response.json();
  const expires = new Date(meta.expires_at);
  $id("meta").textContent = `${core.formatBytes(meta.size_bytes)} · available until ${
    Number.isNaN(expires.getTime()) ? meta.expires_at : expires.toLocaleDateString()
  }`;

  const button = $id("download");
  button.hidden = false;
  button.addEventListener("click", async () => {
    button.disabled = true;
    $id("status").classList.remove("error");
    $id("status").textContent = "Preparing…";
    let sink;
    try {
      const crypto = await core.loadCrypto(
        await (await fetcher("/l/assets/sharely_link.wasm")).arrayBuffer(),
      );
      $id("progress").hidden = false;
      // Ask where to save only once the first chunk has decrypted, so a damaged
      // link fails before the save dialog.
      const target = async () => {
        sink ??= await openSink(link.name, doc, win);
        return sink;
      };
      await core.decryptLink({
        crypto,
        link,
        meta,
        fetchChunk: async (index) => {
          const chunk = await fetcher(`/v1/public/links/${link.linkId}/chunks/${index}`, {
            cache: "no-store",
          });
          if (!chunk.ok) throw new DownloadInterruptedError();
          return new Uint8Array(await chunk.arrayBuffer());
        },
        write: async (bytes) => (await target()).write(bytes),
        onProgress: (done, total) => {
          $id("bar").style.width = `${Math.round((done / total) * 100)}%`;
          $id("status").textContent = `Decrypting… ${done} of ${total}`;
        },
      });
      await (await target()).finish();
      $id("bar").style.width = "100%";
      doc.querySelector(".card").classList.add("is-done");
      $id("status").textContent = "Done. The file was decrypted on this device.";
    } catch (error) {
      await sink?.abort?.();
      if (error?.name === "AbortError") {
        $id("status").textContent = "";
      } else {
        show(error instanceof DownloadInterruptedError
          ? error.message
          : error instanceof core.LinkError ? error.message : "The download failed. Try again.");
      }
      button.disabled = false;
    }
  });
}

if (typeof document !== "undefined") {
  initLinkPage().catch((error) => {
    const card = document.querySelector(".card");
    const icon = $("state-icon");
    const status = $("status");
    card?.classList.add("is-error");
    if (icon) icon.textContent = "!";
    if (status) {
      status.textContent = "Something went wrong loading this link. Please try again.";
      status.classList.add("error");
    }
  });
}
