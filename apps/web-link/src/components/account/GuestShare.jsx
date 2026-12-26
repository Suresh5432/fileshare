import { useRef, useState } from "react";
import { GUEST_DAYS } from "../../lib/account.js";
import { ActionButton } from "../ActionButton.jsx";
import { Dropzone, LinkOptions, NewLink, Picked } from "./SendFile.jsx";
import { TransferCard } from "./Transfers.jsx";

/// Sharing a file by link without an account. Everything else needs one.
export function GuestShare({ link, transfers, actions }) {
  const input = useRef(null);
  const lasts = useRef(null);
  const once = useRef(null);
  const [file, setFile] = useState(null);
  return (
    <section id="guest-share">
      <div className="form">
        <Dropzone input={input} onPick={setFile} />
        <Picked file={file} />
        <LinkOptions lasts={lasts} once={once} most={GUEST_DAYS} />
        <ActionButton id="upload" action={() => actions.shareAsGuest(input.current.files[0], {
          days: Number(lasts.current.value), once: once.current.checked,
        })}>Create encrypted link</ActionButton>
      </div>
      <TransferCard transfers={transfers} />
      <p id="created" hidden={!link}>{link?.url}</p>
      <NewLink created={link} />
      {link && <ActionButton id="delete-link" className="ghost" action={() => actions.deleteGuestLink(link)}>Delete this link</ActionButton>}
      <p className="note">Is the other person with you? <a href="/l/nearby">Send it to a device nearby</a>, of any size.</p>
      <p className="note">No account needed, up to 500 MB. Sign in to send larger files, to send straight to your devices and contacts, and to manage your links later.</p>
    </section>
  );
}
