import { useEffect, useRef, useState } from "react";
import { contactKey } from "../../lib/account.js";
import { badge } from "../../lib/format.js";
import { canWrite, isBlocked } from "../../lib/people.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { useAction } from "../../hooks/useAction.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { GroupPicture } from "./ChatList.jsx";
import { ReceiveCode } from "./ReceiveCode.jsx";
import { SendIcon } from "../Icons.jsx";
import { Radar, offerOf } from "../Radar.jsx";
import { Qr } from "../Qr.jsx";
import { Slider } from "../Slider.jsx";
import { Toggle } from "../Toggle.jsx";

/// Where a file is dropped or browsed for. The input holds the file; `onPick` hears of it.
export function Dropzone({ id = "file", input, onPick }) {
  const [over, setOver] = useState(false);
  const hover = (event) => {
    event.preventDefault();
    setOver(true);
  };
  const drop = (event) => {
    event.preventDefault();
    setOver(false);
    const [file] = event.dataTransfer?.files ?? [];
    if (!file) return;
    // One file at a time, as the rest of the page expects.
    const one = new DataTransfer();
    one.items.add(file);
    input.current.files = one.files;
    onPick(file);
  };
  return (
    <label className={`dropzone${over ? " over" : ""}`} id={id === "file" ? "dropzone" : undefined} htmlFor={id}
      onDragEnter={hover} onDragOver={hover} onDragLeave={() => setOver(false)} onDrop={drop}>
      <span className="orb" aria-hidden="true"><SendIcon width={2.2} /></span>
      <strong>Drop a file here</strong>
      <span>or click to browse</span>
      <input id={id} ref={input} type="file" onChange={(event) => onPick(event.target.files[0])} />
    </label>
  );
}

export function Picked({ id = "picked", file }) {
  if (!file) return null;
  return (
    <div className="picked" id={id}>
      <span className="badge" aria-hidden="true">{badge(file.name, file.type)}</span>
      <div><strong>{file.name}</strong><span>{formatBytes(file.size)}</span></div>
    </div>
  );
}

const NEARBY = "nearby";
const nearbyKey = (id) => `${NEARBY}:${id}`;
/// Chosen when whoever was chosen went away, so that the file never goes to someone else.
const NOBODY = "?";

/// Friends, groups and this account's other devices, to press the one that gets the file.
/// Pressing the chosen one again goes back to everyone nearby.
const Recipients = ({ options, chosen, choose }) => (
  <div id="send-to" className="recipients" role="group" aria-label="Send to a friend or group">
    {options.map(({ value, label, avatar, group }) => (
      <button key={value} type="button" data-to={value} aria-pressed={value === chosen}
        onClick={() => choose(value === chosen ? NEARBY : value)}>
        {group ? <GroupPicture /> : <Avatar number={avatar} name={label} />}
        <span>{label}</span>
        <span className="tick" aria-hidden="true">✓</span>
      </button>
    ))}
  </div>
);

const days = (count) => (count === 1 ? "1 day" : `${count} days`);

/// How long a new link lasts. The plan sets the most.
export const LinkOptions = ({ lasts, once, most }) => (
  <div className="link-options" role="group" aria-label="Link options">
    <strong>Link options</strong>
    <Slider id="link-days" aria-label="Days the link lasts" input={lasts} min={1} max={most} text={days} />
    <Toggle id="link-once" ref={once} label="One download only" note="The link stops working once a download has started" />
  </div>
);

/// Ways to get a new link onto another device: a QR code to scan, the clipboard, and the
/// system's share sheet where the browser has one.
export function NewLink({ created }) {
  const say = useSay();
  if (!created) return null;
  const { url, name } = created;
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
  return (
    <div id="created-tools" className="form">
      <p className="meta created-name">Link to <strong>{name}</strong></p>
      <Qr id="created-qr" text={url} label="The new link as a QR code" />
      <p className="note">Scan the code with the other device's camera, or send the link. Anyone with the whole link can open the file.</p>
      <ActionButton id="copy-link" action={copy}>Copy link</ActionButton>
      <ActionButton id="share-link" hidden={typeof navigator.share !== "function"} action={share}>Share…</ActionButton>
    </div>
  );
}

/// Choosing a file and who gets it, and beside that who is near.
export function SendFile({ view: { id, avatar, devices, contacts, people, blocked, groups, plan }, radar, nearby, target, actions, onConnection }) {
  const input = useRef(null);
  const lasts = useRef(null);
  const once = useRef(null);
  const [file, setFile] = useState(null);
  const [wanted, choose] = useState(NEARBY);
  // Someone's QR code was scanned: the file goes to them without another press.
  const [scanned, setScanned] = useState(false);
  const pick = (value) => {
    setScanned(false);
    choose(value);
  };
  const avatars = new Map(people.map((person) => [person.user_id, person.avatar]));
  // Favourites first, each group in the order of the contacts.
  const friends = contacts.filter(({ user }) => !isBlocked({ blocked }, user)).sort((a, b) => Boolean(b.favourite) - Boolean(a.favourite));
  const options = [
    ...friends.map((contact) => ({ value: contactKey(contact), label: contact.name, avatar: avatars.get(contact.user) })),
    ...groups.filter((group) => group.accepted && canWrite(group, id?.user)).map((group) => ({ value: `group:${group.group_id}`, label: group.name, group: true })),
    ...(devices.some((device) => device.id !== id?.device) ? [{ value: "", label: "My other devices" }] : []),
  ];
  const everyone = [{ value: NEARBY, label: "everyone nearby" }, ...radar.peers.map((peer) => ({ value: nearbyKey(peer.id), label: `${peer.name} (nearby)` })), ...options];
  const goesTo = everyone.find(({ value }) => value === wanted);
  const chosen = goesTo ? wanted : NOBODY;
  useEffect(() => { if (target) pick(target.key); }, [target]);
  // Whoever has the code that was typed or scanned is chosen, if it is one person.
  const [byCode, ...more] = radar.holders;
  const only = byCode && more.length === 0 ? byCode.id : null;
  useEffect(() => { if (only) choose(nearbyKey(only)); }, [only]);
  // Scanned again after someone else was picked.
  useEffect(() => { if (scanned && only) choose(nearbyKey(only)); }, [scanned]);
  const send = async () => {
    const picked = input.current.files[0];
    const to = chosen;
    if (to === NOBODY) throw new Error("Choose who gets the file.");
    if (to === NEARBY) await actions.sendNearby(picked);
    else if (to.startsWith(`${NEARBY}:`)) await actions.sendNearby(picked, to.slice(NEARBY.length + 1));
    else await actions.send(picked, to);
  };
  const [sendNow] = useAction(send);
  const ready = scanned && Boolean(file) && only !== null && chosen === nearbyKey(only);
  useEffect(() => {
    if (!ready) return;
    setScanned(false);
    sendNow();
  }, [ready]);
  // One press connects with someone, and takes the chosen file along.
  const say = useSay();
  const [press] = useAction(async (peer) => {
    const offer = offerOf(radar, peer);
    if (offer) await nearby.accept(offer);
    else if (peer.link === "connected") onConnection(file);
    else if (peer.sending) say(`A file is on its way to ${peer.name}.`);
    else if (peer.link === "asked") say(`Waiting for ${peer.name} to accept.`);
    else {
      if (file) onConnection(file, false);
      await nearby.connect(peer);
    }
  });
  const asked = radar.peers.filter(({ sending }) => sending);
  return (
    <>
      <section className="panel half" id="send-view">
        <h2>Send a file</h2>
        <p className="meta">Choose it, pick where it goes, and send.</p>
        <div className="form">
          <Dropzone input={input} onPick={setFile} />
          <Picked file={file} />
          {options.length > 0 && (
            <div id="send-to-row">
              <p className="send-to-title">Friends and groups</p>
              <Recipients options={options} chosen={chosen} choose={pick} />
            </div>
          )}
          <p className="note" id="goes-to" role="status">
            {goesTo ? <>Send goes to <strong>{goesTo.label}</strong>.</> : "Choose who gets it."}
            {chosen !== NEARBY && <> <button type="button" className="link-button" onClick={() => pick(NEARBY)}>Everyone nearby instead</button></>}
          </p>
          <LinkOptions lasts={lasts} once={once} most={plan?.usage.share_expiry_days ?? 7} />
          <div className="send-buttons">
            <ActionButton id="send" action={send}>Send</ActionButton>
            <ActionButton id="upload" className="ghost" action={() => actions.createLink(input.current.files[0], {
              days: Number(lasts.current.value), once: once.current.checked,
            })}>Create encrypted link</ActionButton>
          </div>
        </div>
      </section>
      <section className="panel half" id="near-you">
        <h2>Near you</h2>
        <p className="meta">Press someone to connect. Once they accept, you can both send and receive.</p>
        <Radar id="send" radar={radar} avatar={avatar} isChosen={(peer) => chosen === NEARBY || chosen === nearbyKey(peer)} onPress={press} />
        <ReceiveCode radar={radar} nearby={nearby} person={byCode?.name} sends={scanned} onScan={() => setScanned(true)} />
        {asked.length > 0 && <button type="button" id="cancel-offers" className="ghost" onClick={() => asked.forEach(({ sending }) => sending())}>Cancel</button>}
      </section>
    </>
  );
}
