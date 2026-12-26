import { useSay } from "../../hooks/useMessages.jsx";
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

export function Devices({ view: { id, devices, login }, actions }) {
  return (
    <section className="panel half" id="your-devices">
      <h2>Your devices</h2>
      <p className="meta">Every browser you sign in to is listed here. Remove one you have lost.</p>
      <Rows id="devices">
        {devices.map((device) => (device.id === id?.device
          ? <Row key={device.id} text={<DeviceName device={device} username={login?.username} here />} />
          : <Device key={device.id} device={device} username={login?.username} actions={actions} />))}
      </Rows>
    </section>
  );
}
