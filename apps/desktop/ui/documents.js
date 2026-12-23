// Notes and synced folders. Both follow the account's other devices while shown.
import { call, pickFile, pickFolder } from "./bridge.js";
import {
  ask, button, card, danger, fail, field, h, item, note, pause, plain, refresh, revealButton, say, showing, size, transfer,
} from "./ui.js";

let openNote = null;
let openFolder = null;
let saved = null;

const online = ({ settings, account }) => Boolean(settings.serverUrl && account);
const needsAccount = "To keep notes and folders on all your devices, create or join an account under Account.";

/// The screen to tell about edits from other devices. There is one, however many syncs
/// are running: one that an earlier screen started may be the one that brings them.
let listener = null;
let following = false;

async function sync(wait) {
  const { changed } = await call("sync", { wait });
  if (changed.length && listener) await listener(changed);
}

/// Edits that came with a directory's sync.
export const documentsChanged = (ids) => listener?.(ids);

export const folderSynced = (id) => showing() === folders && openFolder?.id === id && refresh();

/// Fetch other devices' edits until the screen is left. `changed` gets their ids.
async function follow(signal, changed) {
  listener = changed;
  signal.addEventListener("abort", () => { if (listener === changed) listener = null; }, { once: true });
  if (following) return;
  following = true;
  while (listener) await sync(20).catch(() => pause(10_000));
  following = false;
}

/// Send edits on, without holding the user up or failing what they did when offline.
const send = () => { sync(0).catch(() => {}); };

function list(kind, documents, open) {
  const title = h("input", { maxLength: 200 });
  const noun = kind === "note" ? "note" : "folder";
  return [
    card(null,
      documents.length === 0 && note(`No ${noun}s yet.`),
      documents.map((each) => item(each.title || "Untitled", null, plain("Open", () => { open(each); return ""; })))),
    card(`New ${noun}`, field(kind === "note" ? "Title" : "Name", title), button(`Create ${noun}`, async () => {
      const id = await call(`create_${kind}`, { title: title.value });
      open({ id, title: title.value.trim() });
      send();
      return "";
    })),
  ];
}

const deleteButton = (each, noun, close) => danger(`Delete ${noun}`, async () => {
  if (!await ask(`Delete “${each.title}”?`, "It is deleted on all your devices.", "Delete")) return undefined;
  await call("delete_document", { id: each.id });
  close();
  send();
  return "Deleted.";
});

const renameButton = (each) => plain("Rename", async () => {
  const title = await ask("Rename", "", "Rename", each.title);
  if (title === null) return undefined;
  await call("rename_document", { id: each.id, title });
  each.title = title.trim();
  send();
  return "Renamed.";
});

export async function notes(signal) {
  const status = await call("status");
  if (!status.account) return [note(needsAccount)];
  if (!openNote) {
    if (online(status)) follow(signal, refresh);
    return list("note", await call("notes"), (each) => { openNote = each; });
  }

  const id = openNote.id;
  // What the editor last got from the app. Saving sends it along, so edits that came
  // from another device meanwhile are merged and not overwritten.
  let base = await call("note_text", { id });
  const editor = h("textarea", { value: base, spellcheck: true, "aria-label": openNote.title });
  // Its text then, which can differ from `base` in how lines end.
  let shown = editor.value;
  let saving = Promise.resolve();
  const save = () => {
    saving = saving.then(async () => {
      const text = editor.value;
      const typed = text !== shown;
      const now = typed ? await call("save_note", { id, base, text }) : await call("note_text", { id });
      if (typed) send();
      if (editor.value === text) {
        if (now !== base || typed) place(editor, now);
        [base, shown] = [now, editor.value];
      } else if (typed) {
        // The user typed on meanwhile: their next save is based on what this one sent.
        [base, shown] = [text, text];
      }
    }).catch(fail);
    return saving;
  };
  let timer;
  editor.addEventListener("input", () => { clearTimeout(timer); timer = setTimeout(save, 700); });
  signal.addEventListener("abort", () => { clearTimeout(timer); if (editor.value !== shown) save(); }, { once: true });
  if (online(status)) follow(signal, (ids) => ids.includes(id) && save());
  return [
    h("p", { className: "row" },
      plain("Back", async () => { await save(); openNote = null; return ""; }),
      renameButton(openNote), deleteButton(openNote, "note", () => { openNote = null; })),
    card(openNote.title, editor, note("Saved as you type.")),
  ];
}
notes.title = "Notes";

/// New text in the editor, with the cursor kept by the same words.
function place(editor, text) {
  const { value, selectionStart, selectionEnd } = editor;
  let same = 0;
  while (same < value.length && value[same] === text[same]) same += 1;
  const moved = (at) => (at <= same ? at : Math.max(same, at + text.length - value.length));
  editor.value = text;
  editor.setSelectionRange(moved(selectionStart), moved(selectionEnd));
}

async function add(id, path) {
  const file = await transfer(`Uploading ${path.split(/[\\/]/).pop()}…`, "add_folder_file", { id, path });
  send();
  return `Added ${file.path}.`;
}

/// Files dropped on an open folder go into it. False if none is open.
export async function addDropped(paths) {
  if (showing() !== folders || !openFolder) return false;
  const { id } = openFolder;
  try {
    let message;
    for (const path of paths) message = await add(id, path);
    if (showing() === folders) await refresh();
    say(paths.length > 1 ? `Added ${paths.length} files.` : message);
  } catch (error) {
    fail(error);
  }
  return true;
}

/// Keeping the folder in line with a directory on this computer.
function directoryCard(id, kept) {
  const choose = async () => {
    const directory = await pickFolder();
    if (directory === null) return undefined;
    await call("set_directory", { id, directory });
    // Its outcome is shown on the card, a failure too.
    await transfer("Syncing…", "sync_directory", { id }).catch(() => {});
    return "This folder is kept on this computer now.";
  };
  if (!kept) {
    return card("On this computer",
      note("Keep a folder on this computer in line with this one, both ways: files added, changed or deleted on either side follow on the other."),
      plain("Choose a folder…", choose));
  }
  const { directory, state } = kept;
  return card("On this computer",
    h("p", {}, h("code", { id: "directory" }, directory)),
    state?.error && h("p", { className: "error" }, state.error),
    state?.conflicts?.length > 0 && note(`Changed on two devices, so both were kept: ${state.conflicts.join(", ")}`),
    state?.skipped?.map(({ path, reason }) => note(`Left out for now: ${path} (${reason})`)),
    plain("Sync now", async () => {
      await transfer("Syncing…", "sync_directory", { id });
      return "In line.";
    }),
    " ",
    plain("Stop syncing here", async () => {
      await call("set_directory", { id, directory: null });
      return "Stopped. The files on this computer stay.";
    }));
}

export async function folders(signal) {
  const status = await call("status");
  if (!status.account) return [note(needsAccount)];
  if (online(status)) follow(signal, refresh);
  if (!openFolder) return list("folder", await call("folders"), (each) => { openFolder = each; saved = null; });
  const id = openFolder.id;
  const [files, kept] = await Promise.all([call("folder_files", { id }), call("directory", { id })]);
  return [
    h("p", { className: "row" },
      plain("Back", () => { openFolder = null; return ""; }),
      renameButton(openFolder), deleteButton(openFolder, "folder", () => { openFolder = null; })),
    saved && card("Saved", item(saved.fileName, saved.path, revealButton(saved.path))),
    card(openFolder.title,
      files.length === 0 && note("No files yet."),
      files.map((file) => item(file.path, size(file.size) + (file.onServer ? "" : " · only on the device that added it"),
        plain("Save a copy", async () => {
          saved = await transfer(`Getting ${file.path}…`, "save_folder_file", { id, file: file.path });
          return `Saved ${saved.fileName}.`;
        }),
        !file.onServer && plain("Upload again", async () => {
          await transfer(`Uploading ${file.path}…`, "resend_folder_file", { id, file: file.path });
          send();
          return "Uploaded.";
        }),
        danger("Remove", async () => {
          if (!await ask(`Remove ${file.path}?`, "It is removed from the folder on all your devices.", "Remove")) return undefined;
          await call("remove_folder_file", { id, file: file.path });
          send();
          return "Removed.";
        }))),
      button("Add a file", async () => {
        const path = await pickFile();
        if (path === null) return undefined;
        return add(id, path);
      }),
      note("Or drop files on this window.")),
    directoryCard(id, kept),
  ];
}
folders.title = "Folders";
