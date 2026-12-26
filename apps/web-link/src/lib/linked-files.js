// Files behind links the user opened, which wait in the inbox until they are deleted there.
// The server knows nothing of this list. Sealed like everything in `kept.js`.
import { forget, keep, load } from "./kept.js";

const MOST = 100;
const NAME = "linked";

export const forgetLinked = (session) => forget(session, NAME);
export const keepLinked = (session, files) =>
  keep(session, NAME, files.slice(0, MOST).map(({ id, url, name, size, expires, saved }) => ({ id, url, name, size, expires, saved })));
/// Those that can still be opened, or were saved already.
export const loadLinked = async (session, now = Date.now()) =>
  (await load(session, NAME)).filter(({ expires, saved }) => saved || new Date(expires).getTime() > now);
