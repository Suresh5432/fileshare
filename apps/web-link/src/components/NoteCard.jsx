import { formatDay } from "../lib/format.js";
import { AlertIcon, BellIcon, ChatIcon, ClockIcon, GroupIcon, PersonIcon, ReceiveIcon, SendIcon, Tick } from "./Icons.jsx";

/// What each kind looks like: its icon, its colour, and what it is called when the note
/// does not say.
const KINDS = {
  message: [ChatIcon, "blue", "new message"],
  friend: [PersonIcon, "green", "friends"],
  group: [GroupIcon, "green", "groups"],
  waiting: [ReceiveIcon, "orange", "needs your answer"],
  received: [ReceiveIcon, "green", "saved"],
  sent: [SendIcon, "blue", "sent"],
  error: [AlertIcon, "orange", "needs attention"],
  info: [BellIcon, "blue", "sharely"],
};

/// One notification as a card. `figure` stands large on the right; pressing the card calls
/// `onOpen`, if it leads anywhere.
export function NoteCard({ note, onOpen, children, as: Tag = "div", className = "", ...rest }) {
  const { kind = note.error ? "error" : "info", text, title, label, detail, figure, count, at, to } = note;
  const [Icon, tone, name] = KINDS[kind];
  const heading = title ?? text;
  return (
    <Tag className={`note-card tone-${tone}${title ? "" : " plain"}${note.read ? " read" : ""} ${className}`} {...rest}>
      <span className="note-label"><Icon />{label ?? name}</span>
      <strong className="note-title">{to && onOpen ? <button type="button" className="note-open" onClick={() => onOpen(note)}>{heading}</button> : heading}</strong>
      <span className="note-figure" aria-hidden="true">{figure ?? count ?? (kind === "error" ? "!" : kind === "waiting" ? "?" : <Tick />)}</span>
      {detail && <p className="note-detail">{detail}</p>}
      {at && <span className="note-when"><i aria-hidden="true"><ClockIcon /></i><time dateTime={at.toISOString()}>{formatDay(at)}</time></span>}
      {children}
    </Tag>
  );
}

/// A file on its way, as the front card.
export function FileCard({ card, onToggle }) {
  const { name, percent, detail, paused, direction } = card;
  const parts = detail.split(" · ");
  const label = `${paused ? "paused" : percent >= 80 ? "almost finished" : direction === "sent" ? "sending" : "receiving"}`;
  return (
    <NoteCard as="li" className="moving" id="notification-file" note={{ kind: direction === "sent" ? "sent" : "received", title: name, label, figure: `${percent}%` }}>
      <div className="note-bar" role="progressbar" aria-label={name} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
        <i style={{ flexGrow: percent }} /><i style={{ flexGrow: 100 - percent }} />
      </div>
      <div className="note-foot"><span>{parts[0]}</span><span>{parts.length > 2 ? parts.at(-1) : ""}</span></div>
      <button type="button" className="note-pause" onClick={onToggle}>{paused ? "Resume" : "Pause"}</button>
    </NoteCard>
  );
}
