import { useEffect, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { autosaves, setAutosave } from "../../lib/autosave.js";
import { badge, validFor } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { ActionButton } from "../ActionButton.jsx";
import { Menu } from "../Menu.jsx";
import { Row, Rows } from "../Rows.jsx";

const SEEN = /\.(jpe?g|png|gif|webp|heic|heif|avif|bmp|mp4|mov|m4v|webm|mkv|3gp)$/i;
/// Phones list downloaded pictures and videos in their gallery.
const saveLabel = (name, saved) => (saved ? "Save again" : SEEN.test(name ?? "") ? "Save to gallery" : "Save file");

/// One file in the inbox, whichever way it came. `save` and `remove(fold)` are its menu.
function WaitingFile({ name, details, saved, save, remove, ...rest }) {
  return (
    <Row picture={<span className="badge" aria-hidden="true">{name ? badge(name) : "FILE"}</span>} {...rest}
      text={<><strong>{name ?? "A file"}</strong><small>{details.filter(Boolean).join(" · ")}</small></>}>
      {(fold) => (
        <Menu label={`More for ${name ?? "this file"}`} items={[
          ...(save ? [{ label: saveLabel(name, saved), action: save }] : []),
          { label: "Delete", danger: true, action: () => remove(fold) },
        ]} />
      )}
    </Row>
  );
}

export function Inbox({ view: { open, inbox, linked }, actions }) {
  const say = useSay();
  // Read once the page runs: the built HTML knows no visitor.
  const [auto, setAuto] = useState(false);
  useEffect(() => setAuto(autosaves()), []);
  useEffect(() => { if (open) actions.showLinked(); }, [open, actions]);
  // Deleting everything is asked about first.
  const [asking, setAsking] = useState(false);
  const count = inbox.length + linked.length;
  const unsaved = inbox.filter(({ saved, sender }) => !saved && sender).length + linked.filter(({ saved }) => !saved).length;
  useEffect(() => { if (count === 0) setAsking(false); }, [count]);
  const switchAuto = () => {
    setAutosave(!auto);
    setAuto(!auto);
    say(auto ? "Files wait here until you save them." : "Files from your own devices and people you added nearby are now saved by themselves.", false, "passing");
    if (!auto) actions.look().catch(() => {});
  };
  return (
    <section className="panel" id="waiting">
      <div className="panel-head">
        <div>
          <h2>Inbox</h2>
          <p className="meta">Files people sent you, and those from links you opened. New ones from friends and groups save by themselves, unless you switch that off in the chat settings.</p>
        </div>
        <Menu label="More for the inbox" items={[
          { label: "Save all", disabled: unsaved === 0, action: () => actions.saveAll() },
          { label: "Delete all", danger: true, disabled: count === 0, action: () => setAsking(true) },
          { label: "Save files automatically", checked: auto, action: switchAuto,
            note: "From your own devices, and from people you added who are nearby, while this page is open. Files in chats have their own switch in the chat settings." },
        ]} />
      </div>
      {asking && count > 0 && (
        <div className="ask-delete" id="ask-delete" role="alertdialog" aria-label="Delete everything in the inbox?">
          <p><strong>Delete {count === 1 ? "the file" : `all ${count} files`} from the inbox?</strong> {unsaved > 0 ? "What you have not saved cannot be brought back from here." : "What you saved stays in your downloads."}</p>
          <ActionButton className="ghost" action={async () => setAsking(false)}>Keep</ActionButton>
          <ActionButton id="delete-all" className="danger" action={() => actions.deleteAll()}>Delete all</ActionButton>
        </div>
      )}
      <p id="inbox-empty" className="empty" hidden={count > 0}>Nothing is waiting.</p>
      <Rows id="inbox" still>
        {linked.map((file) => (
          <WaitingFile key={file.id} data-linked={file.id} name={file.name} saved={file.saved}
            details={["From a link", formatBytes(file.size), file.progress !== undefined ? `saving ${file.progress}%` : file.saved ? "in your downloads" : validFor(file.expires)]}
            save={() => actions.saveLinked(file)} remove={(fold) => actions.removeLinked(file, fold)} />
        ))}
        {inbox.map((share) => (
          <WaitingFile key={share.share_id} data-share={share.share_id} name={share.name} saved={share.saved}
            details={[`From ${share.sender?.name || "someone who is not a contact"}`, formatBytes(share.size_bytes),
              !share.sender ? "add the sender under Friends to open it" : share.saved && "in your downloads"]}
            save={share.sender && ((fold) => actions.receive(share, fold ?? (async () => {})))} remove={(fold) => actions.removeShare(share, fold)} />
        ))}
      </Rows>
      <div className="form"><ActionButton id="refresh" action={actions.refresh}>Check now</ActionButton></div>
    </section>
  );
}
