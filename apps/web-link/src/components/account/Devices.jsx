import { useRef, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { Row, Rows } from "../Rows.jsx";

function Device({ device, actions }) {
  const say = useSay();
  const [sure, setSure] = useState(false);
  const remove = async (fold) => {
    if (sure) {
      await actions.removeDevice(device, fold);
      return;
    }
    setSure(true);
    say(`${device.name} will be signed out and cannot be added again with the same key. What it already received stays on it.`);
  };
  return (
    <Row data-device={device.id} text={`${device.name} `}>
      {(fold) => <ActionButton action={() => remove(fold)}>{sure ? "Remove for good" : "Remove"}</ActionButton>}
    </Row>
  );
}

function AddDevice({ actions }) {
  const say = useSay();
  const box = useRef(null);
  const [asked, setAsked] = useState(null);
  const check = async () => {
    setAsked(null);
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
        <p className="note">Add “<span id="approve-name">{asked?.name}</span>”? Approve only if that device shows the fingerprint <code id="approve-fingerprint">{asked?.fingerprint}</code>. It will be able to read this account's files and notes.</p>
        <ActionButton id="approve" action={approve}>Approve</ActionButton>
      </div>
    </div>
  );
}

export function Devices({ view: { id, devices }, actions }) {
  return (
    <section className="panel half" id="people">
      <h2>Your devices</h2>
      <p className="meta">Each has its own key. Remove one you have lost.</p>
      <Rows id="devices">
        {devices.map((device) => (device.id === id?.device
          ? <Row key={device.id} text={`${device.name} (this browser)`} />
          : <Device key={device.id} device={device} actions={actions} />))}
      </Rows>
      <AddDevice actions={actions} />
    </section>
  );
}
