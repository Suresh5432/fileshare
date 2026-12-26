import { useRef, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { CodeFold } from "../CodeFold.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { Row, Rows } from "../Rows.jsx";

/// Whose device it is, then which. An account without a password has no username.
const DeviceName = ({ device: { name }, username, here }) => (
  <><strong>{username ?? name}</strong><small>{[username && name, here && "this browser"].filter(Boolean).join(" · ")}</small></>
);

function Device({ device, username, actions }) {
  const say = useSay();
  return (
    <Row data-device={device.id} text={<DeviceName device={device} username={username} />}>
      {(fold) => (
        <HoldButton action={() => actions.removeDevice(device, fold)} onArm={() => say(
          `${device.name} will be signed out and cannot be added again with the same key. What it already received stays on it.`)}>Hold to remove</HoldButton>
      )}
    </Row>
  );
}

function AddDevice({ actions }) {
  const say = useSay();
  const box = useRef(null);
  const [asked, setAsked] = useState(null);
  // Whether the start of the fingerprint was typed from the new device's screen.
  const [matched, setMatched] = useState(false);
  const check = async () => {
    setAsked(null);
    setMatched(false);
    setAsked(await actions.readRequest(box.current.value));
    say("");
  };
  const approve = async () => {
    await actions.approve(asked);
    setAsked(null);
    box.current.value = "";
  };
  return (
    <div className="form">
      <label htmlFor="approve-request">Add a device</label>
      <textarea id="approve-request" ref={box} rows={4} spellCheck={false} placeholder="Paste the join request the new device shows" />
      <ActionButton id="check" action={check}>Check request</ActionButton>
      <div id="approve-form" className="form" hidden={!asked}>
        <p className="note">Add “<span id="approve-name">{asked?.name}</span>”? It will be able to read this account's files and notes.</p>
        <label htmlFor="approve-code">First 8 characters of that device's fingerprint</label>
        {asked && <CodeFold key={asked.text} id="approve-code" expected={asked.fingerprint} onMatch={() => setMatched(true)} />}
        {/* The start alone could be imitated, so all of it is compared before approving. */}
        <div className="form" hidden={!matched}>
          <p className="note">Approve only if the rest matches too. That device must show <code id="approve-fingerprint">{asked?.fingerprint}</code>.</p>
          <ActionButton id="approve" action={approve}>Approve</ActionButton>
        </div>
      </div>
    </div>
  );
}

export function Devices({ view: { id, devices, login }, actions }) {
  return (
    <section className="panel half" id="your-devices">
      <h2>Your devices</h2>
      <p className="meta">Each has its own key. Remove one you have lost.</p>
      <Rows id="devices">
        {devices.map((device) => (device.id === id?.device
          ? <Row key={device.id} text={<DeviceName device={device} username={login?.username} here />} />
          : <Device key={device.id} device={device} username={login?.username} actions={actions} />))}
      </Rows>
      <AddDevice actions={actions} />
    </section>
  );
}
