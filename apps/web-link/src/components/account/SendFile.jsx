import { useEffect, useRef, useState } from "react";
import { contactKey } from "../../lib/account.js";
import { badge } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { SendIcon } from "../Icons.jsx";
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

/// The recipients as faces that spread apart, and as a list. Both make the same choice,
/// which the list holds.
function Recipients({ select, options, target }) {
  const [chosen, setChosen] = useState(null);
  // The list keeps its choice while people come and go; follow it.
  useEffect(() => setChosen(select.current.value), [select, options]);
  useEffect(() => {
    if (!target) return;
    select.current.value = target.key;
    setChosen(target.key);
  }, [select, target]);
  return (
    <>
      <div id="people-stack" className="people" role="group" aria-label="Send to">
        {options.slice(0, 6).map(({ value, label }, index) => (
          <button key={value} type="button" className={`face tone-${index % 5}`} title={label}
            aria-label={`Send to ${label}`} aria-pressed={value === chosen}
            onClick={() => {
              select.current.value = value;
              setChosen(value);
            }}>{[...label][0]?.toUpperCase() ?? "?"}</button>
        ))}
      </div>
      <select id="send-to" ref={select} onChange={(event) => setChosen(event.target.value)}>
        {options.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
      </select>
    </>
  );
}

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

export function SendFile({ view: { id, devices, contacts, groups, plan, created }, target, actions }) {
  const input = useRef(null);
  const select = useRef(null);
  const lasts = useRef(null);
  const once = useRef(null);
  const [file, setFile] = useState(null);
  // Favourites first, each group in the order of the contacts.
  const people = [...contacts].sort((a, b) => Boolean(b.favourite) - Boolean(a.favourite));
  const options = [
    ...(devices.some((device) => device.id !== id?.device) ? [{ value: "", label: "My other devices" }] : []),
    ...people.map((contact) => ({ value: contactKey(contact), label: contact.name })),
    ...groups.filter(({ accepted }) => accepted).map((group) => ({ value: `group:${group.group_id}`, label: `${group.name} (group)` })),
  ];
  const nobody = options.length === 0;
  return (
    <section className="panel half" id="send-view">
      <h2>Send a file</h2>
      <p className="meta">Choose it, pick where it goes, and send.</p>
      <div className="form">
        <Dropzone input={input} onPick={setFile} />
        <Picked file={file} />
        <div className="form" id="send-to-row" hidden={nobody}>
          <label htmlFor="send-to">Send to</label>
          <Recipients select={select} options={options} target={target} />
        </div>
        <p className="note" id="send-to-nobody" hidden={!nobody}>Create a link to send this to anyone. To send straight to a device or a person, <a href="#people">add a device or a friend</a> first.</p>
        <LinkOptions lasts={lasts} once={once} most={plan?.usage.share_expiry_days ?? 7} />
        <div className="send-buttons">
          <ActionButton id="send" hidden={nobody} action={() => actions.send(input.current.files[0], select.current.value)}>Send</ActionButton>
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
