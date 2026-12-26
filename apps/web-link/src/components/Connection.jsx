import { useEffect, useRef, useState } from "react";
import { useAction } from "../hooks/useAction.js";
import { useSay } from "../hooks/useMessages.jsx";
import { badge } from "../lib/format.js";
import { connectionIn, connectionOf, readConnection, spaced } from "../lib/nearby.js";
import { formatBytes } from "../lib/sharely-link-core.js";
import { ActionButton } from "./ActionButton.jsx";
import { Avatar } from "./Avatar.jsx";
import { Form } from "./Form.jsx";
import { AttachIcon, BackIcon, SendIcon } from "./Icons.jsx";
import { Menu } from "./Menu.jsx";
import { Qr } from "./Qr.jsx";
import { ScanButton } from "./Scanner.jsx";

const Picture = ({ peer }) => <Avatar number={peer.avatar} name={peer.username ?? peer.label} />;

/// Asks whether to connect with whoever wants to, over the page. Closing it declines.
export function ConnectPopup({ peers, nearby }) {
  const box = useRef(null);
  const peer = peers.find(({ link }) => link === "asks");
  const id = peer?.id;
  useEffect(() => {
    if (!id || box.current.open) return;
    box.current.showModal();
    // Neither answer is picked beforehand.
    box.current.focus();
  }, [id]);
  if (!peer) return null;
  const who = peer.kind === "own" ? "Your own account" : peer.kind === "contact" || peer.friend === "friend" ? "Your friend" : "Not your friend";
  return (
    <dialog ref={box} id="connect-popup" tabIndex={-1} aria-labelledby="connect-title" onCancel={(event) => {
      event.preventDefault();
      nearby.disconnect(peer).catch(() => {});
    }}>
      <Picture peer={peer} />
      <h2 id="connect-title">{peer.name} wants to connect</h2>
      <p className="meta">{who}</p>
      <p className="note">Once connected, you can both send files, and they arrive without asking each time.
        {peer.others > 0 ? ` ${peer.others === 1 ? "1 other person is" : `${peer.others} other people are`} already connected and can send to you too.` : ""} Anyone you or they invite joins as well.</p>
      <div className="popup-buttons">
        <ActionButton className="ghost decline" action={() => nearby.disconnect(peer)}>Decline</ActionButton>
        <ActionButton className="accept" action={() => nearby.connect(peer)}>Accept</ActionButton>
      </div>
    </dialog>
  );
}

/// Joining a connection others are in, by its ID or QR code.
export function JoinConnection({ nearby }) {
  const typed = useRef(null);
  const enter = async () => {
    const id = readConnection(typed.current.value);
    if (!id) throw new Error("A connection ID is 10 letters and numbers, without I, O, 0 or 1.");
    await nearby.enter(id);
    typed.current.value = "";
  };
  const [scanned] = useAction((id) => nearby.enter(id));
  return (
    <div className="receive-code" id="join-connection">
      <Form id="join-form" buttonId="join-button" button="Join" action={enter}>
        <label htmlFor="connection-id">Join a connection by its ID</label>
        <input id="connection-id" ref={typed} placeholder="ABC 234 WXYZ" autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={14} />
      </Form>
      <ScanButton id="scan-connection" label="Camera, looking for the QR code of a connection" read={connectionIn} onFound={scanned}
        other="That is not the QR code of a connection. It is on their Connection page.">Scan its QR code</ScanButton>
    </div>
  );
}

const STATUS = { waiting: "Pending", moving: "Sending", done: "Completed", failed: "Failed", cancelled: "Cancelled" };
const how = ({ status, percent, direction }) => (status === "moving" ? `${direction === "sent" ? "Sending" : "Receiving"} ${percent}%` : STATUS[status]);

/// How a file sent to several people is doing, as one.
function together(parts) {
  if (parts.length === 1) return { ...parts[0], text: how(parts[0]) };
  const percent = Math.round(parts.reduce((sum, one) => sum + (one.status === "done" ? 100 : one.percent), 0) / parts.length);
  const count = (status) => parts.filter((one) => one.status === status).length;
  const status = count("moving") > 0 ? "moving" : count("waiting") > 0 ? "waiting" : count("done") > 0 ? "done" : parts[0].status;
  const done = count("done");
  const text = status === "done" && done < parts.length ? `Completed for ${done} of ${parts.length}` : how({ status, percent, direction: "sent" });
  return { status, percent, text };
}

/// One file as a message: on the right if it was sent from here.
function FileMessage({ parts, nearby }) {
  const [{ name, size, direction, who, avatar, picture, at }] = parts;
  const { status, percent, text } = together(parts);
  const running = parts.filter((one) => one.status === "moving" || one.status === "waiting");
  const mine = direction === "sent";
  return (
    <li className={`file-message${mine ? " mine" : ""}`} data-direction={direction} data-status={status}>
      {!mine && <Avatar number={avatar} name={picture} />}
      <div className="file-bubble">
        <span className="file-who">{mine ? `You to ${parts.length === 1 ? who : `${parts.length} people`}` : who}</span>
        <div className="file-about">
          <span className="badge" aria-hidden="true">{badge(name)}</span>
          <div><strong>{name}</strong><small>{formatBytes(size)}</small></div>
        </div>
        <div className="progress" role="progressbar" aria-label={name} aria-valuemin={0} aria-valuemax={100} aria-valuenow={status === "done" ? 100 : percent}>
          <div className="bar" style={{ width: `${status === "done" ? 100 : percent}%` }} />
        </div>
        <div className="file-foot">
          <span className={`file-status ${status}`}>{text}{!mine && status === "done" && " · saved in your downloads"}</span>
          {running.length > 0 && <button type="button" className="link-button" onClick={() => nearby.cancel(running.map(({ id }) => id))}>Cancel</button>}
          <time dateTime={at.toISOString()}>{at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}</time>
        </div>
        {parts.length > 1 && (
          <ul className="file-parts">
            {parts.map((one) => <li key={one.id}><span>{one.who}</span><span className={`file-status ${one.status}`}>{how(one)}</span></li>)}
          </ul>
        )}
      </div>
    </li>
  );
}

/// The files that went between the people connected, oldest first.
function Thread({ shared, nearby }) {
  const list = useRef(null);
  const batches = new Map();
  for (const one of [...shared].reverse()) batches.set(one.batch, [...(batches.get(one.batch) ?? []), one]);
  const messages = [...batches.values()];
  const count = messages.length;
  useEffect(() => { list.current.scrollTop = list.current.scrollHeight; }, [count]);
  return (
    <ul className="file-thread" id="shared-files" ref={list} aria-label="Files sent and received" aria-live="polite">
      {count === 0 && <li className="file-none"><SendIcon /><strong>No files yet</strong><span>What you send and receive here shows up as a conversation.</span></li>}
      {messages.map((parts) => <FileMessage key={parts[0].batch} parts={parts} nearby={nearby} />)}
    </ul>
  );
}

/// The connection's ID, which others join with, and the menu for it.
function Invitation({ id, nearby }) {
  const say = useSay();
  const [open, setOpen] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(spaced(id));
    say("Connection ID copied.", false, "passing");
  };
  return (
    <>
      {id && <span className="connection-id"><small>Connection ID</small><strong id="connection-code">{spaced(id)}</strong></span>}
      <Menu label="More for this connection" items={[
        ...(id ? [
          { label: "Copy ID", action: copy },
          { label: open ? "Hide QR code" : "QR code", action: () => setOpen(!open) },
        ] : []),
        { label: "Leave", danger: true, action: () => nearby.part() },
      ]} />
      {id && open && (
        <div className="connection-qr" id="connection-qr">
          <Qr text={`${location.origin}/l/nearby#${id}`} label="QR code to join this connection" />
          <p className="note">Scan this to join, or enter the ID on Send or Receive in Sharely. Whoever has it can join without asking, and can then send files to everyone here.</p>
          <button type="button" className="ghost" onClick={() => setOpen(false)}>Close</button>
        </div>
      )}
    </>
  );
}

/// Being connected with one or more people, as a space of its own: who is in it, how others
/// join, and the files that went either way. `files` are those chosen but not sent yet;
/// `onBack`, where there is one, goes elsewhere and stays connected.
export function Connection({ state, avatar, nearby, files, setFiles, onBack }) {
  const input = useRef(null);
  const { me, avatar: worn, here: linked, people, shared, connection } = connectionOf(state);
  const whole = linked.length > 0 && !people.some(({ away }) => away);
  // Drawn again after a reload, it is simply there.
  const [still] = useState(Boolean(state.away));
  useEffect(() => { if (avatar != null) nearby.wear(avatar); }, [nearby, avatar]);
  // One person's id, or null for everyone.
  const [to, setTo] = useState(null);
  const [over, setOver] = useState(false);
  const only = linked.find(({ id }) => id === to);
  const add = (list) => setFiles([...files, ...list]);
  const send = async () => {
    if (to && !only) {
      setTo(null);
      throw new Error("They left. Choose again who gets the file.");
    }
    nearby.share(files, only && [only.id]);
    setFiles([]);
  };
  const hover = (event) => {
    event.preventDefault();
    setOver(true);
  };
  const choice = (id, label, picture) => (
    <button key={id ?? "all"} type="button" aria-pressed={to === id} onClick={() => setTo(id)}>{picture}<span>{label}</span></button>
  );
  return (
    <section className={`panel connection${over ? " over" : ""}${still ? " still" : ""}`} id="connection" onDragEnter={hover} onDragOver={hover}
      onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) setOver(false); }}
      onDrop={(event) => {
        event.preventDefault();
        setOver(false);
        add(event.dataTransfer.files);
      }}>
      <header>
        {onBack && <button type="button" id="connection-back" className="icon-button" aria-label="Back to Sharely, and stay connected" title="Back, and stay connected" onClick={onBack}><BackIcon /></button>}
        <ul className="linked-people" aria-label="People connected">
          <li title="You"><Avatar number={avatar ?? worn} name={me} /></li>
          {people.map((peer, index) => <li key={`${index} ${peer.name}`} data-member={peer.away ? undefined : peer.name} title={peer.name}><Picture peer={peer} /></li>)}
        </ul>
        <div className="connection-name">
          <h2>{people.length === 0 ? "Your connection" : people.length === 1 ? people[0].name : `${people.length + 1} people`}</h2>
          <p className="meta">{!whole ? "Reconnecting…" : people.length === 1 ? "Connected" : `You, ${people.map(({ name }) => name).join(", ")}`}</p>
        </div>
        <Invitation id={connection} nearby={nearby} />
      </header>
      <Thread shared={shared} nearby={nearby} />
      <footer>
        {files.length > 0 && (
          <ul className="chosen-files" aria-label="Files to send">
            {files.map((file, index) => (
              <li key={`${index} ${file.name}`}><span>{file.name}</span><small>{formatBytes(file.size)}</small>
                <button type="button" className="link-button" aria-label={`Remove ${file.name}`} onClick={() => setFiles(files.filter((one) => one !== file))}>×</button></li>
            ))}
          </ul>
        )}
        {people.length > 1 && (
          <div className="share-to" role="group" aria-label="Who gets the files">
            {choice(null, "Everyone")}
            {people.map((peer) => choice(peer.id, peer.name, <Picture peer={peer} />))}
          </div>
        )}
        <div className="connection-send">
          <label htmlFor="share-file"><AttachIcon />Choose files
            <input id="share-file" ref={input} type="file" multiple onChange={(event) => {
              add(event.target.files);
              // So that the same file can be chosen again.
              event.target.value = "";
            }} />
          </label>
          <span className="meta">or drop them here</span>
          <ActionButton id="share" disabled={files.length === 0 || linked.length === 0} action={send}>{people.length === 1 || only ? `Send to ${(only ?? people[0]).name}` : "Send to everyone"}</ActionButton>
        </div>
      </footer>
    </section>
  );
}
