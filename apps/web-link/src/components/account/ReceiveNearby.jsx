import { Qr } from "../Qr.jsx";
import { Radar } from "../Radar.jsx";

const HERE_ONLY = /^(localhost|127\.0\.0\.1|\[::1\])$/;

/// Receiving from someone in the same place: a code to scan, and who is near. `open`
/// while the Receive screen is shown.
export function ReceiveNearby({ radar, avatar, open }) {
  const { room, on } = radar;
  return (
    <section className="panel half" id="receive">
      <h2>Receive a file</h2>
      <p className="meta">Ask the other person to scan this with their phone&apos;s camera. They need no account.</p>
      <div className="scan" data-on={on} data-room={room}>
        {room && open && <Qr id="receive-qr" text={`${location.origin}/l/nearby#${room}`} label="QR code to send a file to this browser" />}
      </div>
      {open && HERE_ONLY.test(location.hostname) && (
        <p className="note">This copy of Sharely runs on this computer only, so a phone cannot open the code. Another browser on this computer can.</p>
      )}
      <h3>Near you</h3>
      <Radar id="receive" radar={radar} avatar={avatar} />
    </section>
  );
}
