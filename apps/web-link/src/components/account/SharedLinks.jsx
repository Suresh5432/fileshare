import { useEffect, useRef, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { badge, validFor } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { calm } from "../../lib/gestures.js";
import { Menu } from "../Menu.jsx";
import { Qr } from "../Qr.jsx";
import { Row, Rows } from "../Rows.jsx";

const opened = ({ download_count: count, max_downloads: most }) =>
  (most === 1 ? "works once" : count === 0 ? "not downloaded yet" : count === 1 ? "downloaded once" : `downloaded ${count} times`);

/// A link's QR code, brought into view as they appear.
function LinkCode({ url, name }) {
  const box = useRef(null);
  useEffect(() => { box.current.scrollIntoView({ block: "center", behavior: calm() ? "auto" : "smooth" }); }, []);
  return (
    <div className="link-code" ref={box}>
      <Qr text={url} label={`The link to ${name} as a QR code`} />
      <p className="note">Scan this with the other device, or copy the link from the ⋯ menu. Anyone with it can open the file.</p>
    </div>
  );
}

function SharedLink({ link, isOpen, setOpen, actions }) {
  const say = useSay();
  const { link_id: id, name, url, completed } = link;
  const copy = async () => {
    await navigator.clipboard.writeText(url);
    say("Link copied.");
  };
  const share = async () => {
    try {
      await navigator.share({ title: name, url });
    } catch (error) {
      // Closing the share sheet is not a failure.
      if (error?.name !== "AbortError") throw error;
    }
  };
  const details = [formatBytes(link.size_bytes), ...(completed ? [validFor(link.expires_at), opened(link)] : ["not finished uploading"])];
  const usable = url && completed;
  return (
    <Row data-link={id} picture={<span className="badge" aria-hidden="true">{name ? badge(name) : "FILE"}</span>}
      text={<><strong>{name ?? "A file shared from another browser"}</strong><small>{details.join(" · ")}</small></>}>
      {(fold) => (
        <>
          <Menu label={`More for the link to ${name ?? "this file"}`} items={[
            ...(usable ? [
              { label: "Copy link", action: copy },
              { label: isOpen ? "Hide QR code" : "QR code", action: () => setOpen(isOpen ? null : id) },
              ...(typeof navigator.share === "function" ? [{ label: "Share…", action: share }] : []),
            ] : []),
            { label: "Turn off link", danger: true, action: () => actions.revokeLink(id, fold) },
          ]} />
          {usable && isOpen && <LinkCode url={url} name={name} />}
        </>
      )}
    </Row>
  );
}

/// `shown` while its screen is: how often a link was used is asked for again then. A link
/// just made is shown with its QR code.
export function SharedLinks({ view: { open, links, created }, shown, actions }) {
  const [code, setCode] = useState(null);
  useEffect(() => {
    if (open && shown) actions.showLinks().catch(() => {});
  }, [open, shown, actions]);
  useEffect(() => setCode(created?.id ?? null), [created]);
  // Newest first. The one just made is known even where the browser could not keep it.
  const all = links.map((link) => (link.link_id === created?.id ? { ...link, ...created } : link)).reverse();
  return (
    <section className="panel" id="shared-links">
      <h2>Links you have shared</h2>
      <p className="meta">Anyone with one of these links can download its file, without an account. Turn a link off to stop that.</p>
      <Rows id="links" still data-empty="No links yet.">
        {all.map((link) => <SharedLink key={link.link_id} link={link} isOpen={code === link.link_id} setOpen={setCode} actions={actions} />)}
      </Rows>
      {all.some(({ url }) => !url) && <p className="note">A link can only be copied again in the browser that made it, until you sign out there.</p>}
    </section>
  );
}
