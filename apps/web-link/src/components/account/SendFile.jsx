import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { contactKey } from "../../lib/account.js";
import { badge } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { SendIcon } from "../Icons.jsx";
import { Radar } from "../Radar.jsx";
import { Qr } from "../Qr.jsx";
import { Slider } from "../Slider.jsx";
import { Toggle } from "../Toggle.jsx";

/// Where a file is dropped or browsed for. The input holds the file; `onPick` hears of it.
export function Dropzone({ input, onPick }) {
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
    <label className={`dropzone${over ? " over" : ""}`} id="dropzone" htmlFor="file"
      onDragEnter={hover} onDragOver={hover} onDragLeave={() => setOver(false)} onDrop={drop}>
      <span className="orb" aria-hidden="true"><SendIcon width={2.2} /></span>
      <strong>Drop a file here</strong>
      <span>or click to browse</span>
      <input id="file" ref={input} type="file" onChange={(event) => onPick(event.target.files[0])} />
    </label>
  );
}

export function Picked({ file }) {
  if (!file) return null;
  return (
    <div className="picked" id="picked">
      <span className="badge" id="picked-badge" aria-hidden="true">{badge(file.name, file.type)}</span>
      <div><strong id="picked-name">{file.name}</strong><span id="picked-size">{formatBytes(file.size)}</span></div>
    </div>
  );
}

const NEARBY = "nearby";
const nearbyKey = (id) => `${NEARBY}:${id}`;
/// Chosen when whoever was chosen went away, so that the file never goes to someone else.
const NOBODY = "?";

/// Friends, groups and devices as faces that spread apart, and everyone as a list. Both
/// make the same choice, which the list holds.
const Recipients = ({ select, options, chosen, choose }) => (
  <>
    <div id="people-stack" className="people" role="group" aria-label="Friends and groups">
      {options.filter(({ value }) => !value.startsWith(NEARBY)).slice(0, 6).map(({ value, label }, index) => (
        <button key={value} type="button" className={`face tone-${index % 5}`} title={label}
          aria-label={`Send to ${label}`} aria-pressed={value === chosen}
          onClick={() => choose(value)}>{[...label][0]?.toUpperCase() ?? "?"}</button>
      ))}
    </div>
    <select id="send-to" ref={select} defaultValue={NEARBY} onChange={(event) => choose(event.target.value)}>
      <option value={NOBODY} hidden>Choose who gets it</option>
      {options.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
    </select>
  </>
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
      <Qr id="created-qr" text={url} label="The new link as a QR code" />
      <p className="note">Scan the code with the other device's camera, or send the link. Anyone with the whole link can open the file.</p>
      <ActionButton id="copy-link" action={copy}>Copy link</ActionButton>
      <ActionButton id="share-link" hidden={typeof navigator.share !== "function"} action={share}>Share…</ActionButton>
    </div>
  );
}

export function SendFile({ view: { id, avatar, devices, contacts, groups, plan, created }, radar, target, actions }) {
  const input = useRef(null);
  const select = useRef(null);
  const lasts = useRef(null);
  const once = useRef(null);
  const [file, setFile] = useState(null);
  const [chosen, setChosen] = useState(NEARBY);
  // Favourites first, each group in the order of the contacts.
  const people = [...contacts].sort((a, b) => Boolean(b.favourite) - Boolean(a.favourite));
  const options = [
    { value: NEARBY, label: "Everyone nearby" },
    ...radar.peers.map((peer) => ({ value: nearbyKey(peer.id), label: `${peer.name} (nearby)` })),
    ...(devices.some((device) => device.id !== id?.device) ? [{ value: "", label: "My other devices" }] : []),
    ...people.map((contact) => ({ value: contactKey(contact), label: contact.name })),
    ...groups.filter(({ accepted }) => accepted).map((group) => ({ value: `group:${group.group_id}`, label: `${group.name} (group)` })),
  ];
  const choose = (value) => {
    select.current.value = value;
    setChosen(value);
  };
  // The list keeps its choice while people come and go; follow it, unless it went away.
  const values = options.map(({ value }) => value).join(" ");
  useLayoutEffect(() => {
    setChosen((before) => {
      if (before !== NOBODY && !values.split(" ").includes(before)) select.current.value = NOBODY;
      return select.current.value;
    });
  }, [values]);
  useEffect(() => {
    if (!target) return;
    select.current.value = target.key;
    setChosen(target.key);
  }, [target]);
  const send = async () => {
    const picked = input.current.files[0];
    const to = select.current.value;
    if (to === NOBODY) throw new Error("Choose who gets the file.");
    if (to === NEARBY) await actions.sendNearby(picked);
    else if (to.startsWith(`${NEARBY}:`)) await actions.sendNearby(picked, to.slice(NEARBY.length + 1));
    else await actions.send(picked, to);
  };
  const asked = radar.peers.filter(({ sending }) => sending);
  return (
    <section className="panel half" id="send-view">
      <h2>Send a file</h2>
      <p className="meta">Choose it, pick where it goes, and send.</p>
      <div className="form">
        <Dropzone input={input} onPick={setFile} />
        <Picked file={file} />
        <h3>Near you</h3>
        <Radar id="send" radar={radar} avatar={avatar} isChosen={(peer) => chosen === NEARBY || chosen === nearbyKey(peer)}
          onChoose={(peer) => choose(chosen === nearbyKey(peer) ? NEARBY : nearbyKey(peer))} />
        {asked.length > 0 && <button type="button" id="cancel-offers" className="ghost" onClick={() => asked.forEach(({ sending }) => sending())}>Cancel</button>}
        <div className="form" id="send-to-row">
          <label htmlFor="send-to">Send to</label>
          <Recipients select={select} options={options} chosen={chosen} choose={choose} />
        </div>
        <p className="note">{chosen === NEARBY ? "Everyone on the radar is offered the file, and each of them accepts it or not. Press one of them to send only to them."
          : <>To send whenever you like, <a href="#people">add a friend</a> or <a href="#settings">another device</a>.</>}</p>
        <LinkOptions lasts={lasts} once={once} most={plan?.usage.share_expiry_days ?? 7} />
        <div className="send-buttons">
          <ActionButton id="send" action={send}>Send</ActionButton>
          <ActionButton id="upload" className="ghost" action={() => actions.createLink(input.current.files[0], {
            days: Number(lasts.current.value), once: once.current.checked,
          })}>Create encrypted link</ActionButton>
        </div>
      </div>
      <p id="created" hidden={!created}>{created?.url}</p>
      <NewLink created={created} />
    </section>
  );
}
