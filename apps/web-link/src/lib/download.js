// What the download page does, without the page itself.
import { openSink } from "./save.js";
import * as linkCore from "./sharely-link-core.js";

export class DownloadInterruptedError extends Error {
  constructor() {
    super("The download was interrupted. Try again.");
    this.name = "DownloadInterruptedError";
  }
}

const browserFetch = (...request) => fetch(...request);

/// Ask the server about a link. `null` when it has expired, was removed, or has reached
/// its download limit.
export async function describeLink(link, fetcher = browserFetch) {
  const response = await fetcher(`/v1/public/links/${link.linkId}`, { cache: "no-store" });
  return response.ok ? response.json() : null;
}

/// Fetch, decrypt and save a link's file. Resolves to whether it is known to be on disk.
export async function downloadLink({ link, meta, onProgress = () => {}, fetcher = browserFetch, core = linkCore, open = openSink }) {
  const crypto = await core.loadCrypto(
    await (await fetcher("/l/assets/sharely_link.wasm")).arrayBuffer(),
  );
  // Ask where to save only once the first chunk has decrypted, so a damaged
  // link fails before the save dialog.
  let sink;
  const target = async () => {
    sink ??= await open(link.name);
    return sink;
  };
  try {
    await core.decryptLink({
      crypto,
      link,
      meta,
      fetchChunk: async (index) => {
        const chunk = await fetcher(`/v1/public/links/${link.linkId}/chunks/${index}`, { cache: "no-store" });
        if (!chunk.ok) throw new DownloadInterruptedError();
        return new Uint8Array(await chunk.arrayBuffer());
      },
      write: async (bytes) => (await target()).write(bytes),
      onProgress,
    });
    return await (await target()).finish();
  } catch (error) {
    await sink?.abort?.();
    throw error;
  }
}

/// What to tell the user about a failed download.
export const failureText = (error) =>
  error instanceof DownloadInterruptedError || error instanceof linkCore.LinkError
    ? error.message
    : "The download failed. Try again.";
