// The links this browser made, with their names and keys, to copy them again. The server
// knows neither. Sealed like everything in `kept.js`, and gone at sign-out.
import { forget, keep, load } from "./kept.js";

const MOST = 200;
const NAME = "links";

export const forgetLinks = (session) => forget(session, NAME);
/// Returns whether it is kept.
export const keepLink = async (session, { id, name, url }) =>
  keep(session, NAME, [{ id, name, url }, ...await load(session, NAME)].slice(0, MOST));

/// The server's links with what this browser knows of them, less what is gone.
export async function nameLinks(session, links) {
  const kept = await load(session, NAME);
  const there = kept.filter(({ id }) => links.some((link) => link.link_id === id));
  if (there.length < kept.length) await keep(session, NAME, there);
  const known = new Map(there.map((one) => [one.id, one]));
  return links.map((link) => ({ ...link, name: known.get(link.link_id)?.name, url: known.get(link.link_id)?.url }));
}
