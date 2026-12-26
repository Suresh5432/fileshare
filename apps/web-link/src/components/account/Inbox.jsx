import { day } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { AutoSave } from "../AutoSave.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { Row, Rows } from "../Rows.jsx";

function WaitingFile({ share, actions }) {
  // Where the browser cannot tell that a download arrived, the user says so.
  const { sender, saved } = share;
  const from = `From ${sender?.name || "someone who is not a contact"} · ${formatBytes(share.size_bytes)} `;
  const text = share.name ? <><strong>{share.name}</strong><small>{from}{saved && "· in your downloads"}</small></> : from;
  if (!sender) return <Row data-share={share.share_id} text={`${from}Add the sender under Friends to open it.`} />;
  return (
    <Row data-share={share.share_id} text={text}>
      {(fold) => (
        <>
          <ActionButton className="save" action={() => actions.receive(share, fold)}>{saved ? "Save again" : "Accept"}</ActionButton>
          <ActionButton className="ghost decline" hidden={saved} action={() => actions.removeShare(share, fold)}>Decline</ActionButton>
          <ActionButton className="done" hidden={!saved} action={() => actions.removeShare(share, fold)}>Remove from inbox</ActionButton>
        </>
      )}
    </Row>
  );
}

const SharedLink = ({ link, actions }) => (
  <Row text={`${link.link_id} · ${formatBytes(link.size_bytes)} · ${link.completed ? "ready" : "pending"}${link.max_downloads === 1 ? " · one download" : ""} · until ${day(link.expires_at)} `}>
    {(fold) => <ActionButton action={() => actions.revokeLink(link.link_id, fold)}>Revoke</ActionButton>}
  </Row>
);

export function Inbox({ view: { inbox }, actions }) {
  return (
    <section className="panel half" id="waiting">
      <h2>Inbox</h2>
      <p className="meta">Files people sent you. Nothing is downloaded until you accept it.</p>
      <AutoSave onTurnOn={() => actions.look().catch(() => {})} />
      <p id="inbox-empty" className="empty" hidden={inbox.length > 0}>Nothing is waiting.</p>
      <Rows id="inbox">
        {inbox.map((share) => <WaitingFile key={share.share_id} share={share} actions={actions} />)}
      </Rows>
      <div className="form"><ActionButton id="refresh" action={actions.refresh}>Check now</ActionButton></div>
    </section>
  );
}

export function SharedLinks({ view: { links }, actions }) {
  return (
    <section className="panel half" id="shared-links">
      <h2>Links you have shared</h2>
      <Rows id="links" data-empty="No links yet.">
        {links.map((link) => <SharedLink key={link.link_id} link={link} actions={actions} />)}
      </Rows>
      <p className="note">Revoking a link stops anyone from opening it again.</p>
    </section>
  );
}
