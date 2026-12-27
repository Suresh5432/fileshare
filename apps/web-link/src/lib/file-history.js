// What was sent and received in this browser, and with whom. The server knows neither the
// names of files nor who the other person was. Sealed like everything in `kept.js`, and gone
// at sign-out.
import { forget, keep, load } from "./kept.js";

export const MOST = 300;
const NAME = "files";

/// Counts sign-outs and clearings, so that a file under way then does not bring the list back.
let cleared = 0;
/// One change after another: several files can arrive at once.
let last = Promise.resolve();
const change = (session, edit) => {
  const mine = cleared;
  const next = last.then(async () => {
    const files = edit(await load(session, NAME));
    // Cleared meanwhile.
    if (mine !== cleared) return [];
    await keep(session, NAME, files);
    return files;
  });
  last = next.catch(() => {});
  return next;
};

export const loadFiles = async (session) => {
  await last;
  return load(session, NAME);
};
/// `who` is the person, group or device it went to or came from; `null` for a link. Each
/// returns the new list, newest first.
export const addFile = (session, { direction, name, size, who = null }, at = Date.now()) =>
  change(session, (files) => [{ id: crypto.randomUUID(), direction, name, size, who, at }, ...files].slice(0, MOST));
export const removeFile = (session, id) => change(session, (files) => files.filter((one) => one.id !== id));
/// Forget only what was sent, or only what was received.
export const clearFiles = (session, direction) => change(session, (files) => files.filter((one) => one.direction !== direction));

export function forgetFiles(session) {
  cleared += 1;
  forget(session, NAME);
}
