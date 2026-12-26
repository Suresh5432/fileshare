// What is under the bell, kept until it is cleared or the account signs out. It names
// files and people and quotes messages. No DOM here.
import { forget, keep, load } from "./kept.js";

export const forgetNotes = (session) => forget(session, "notes");
export const saveNotes = (session, notes) => keep(session, "notes", notes);
/// Those kept, newest first.
export const loadNotes = async (session) =>
  (await load(session, "notes")).map((note, index) => ({ ...note, id: `kept-${index}`, at: new Date(note.at) }));
