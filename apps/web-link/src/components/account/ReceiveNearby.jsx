import { spaced } from "../../lib/nearby.js";
import { ActionButton } from "../ActionButton.jsx";
import { useSay } from "../../hooks/useMessages.jsx";
import { Qr } from "../Qr.jsx";
import { useAction } from "../../hooks/useAction.js";
import { JoinConnection } from "../Connection.jsx";
import { Radar, offerOf } from "../Radar.jsx";

const HERE_ONLY = /^(localhost|127\.0\.0\.1|\[::1\])$/;

/// Receiving from someone in the same place: a code to scan, and beside it who is near.
/// `open` while the Receive screen is shown.
export function ReceiveNearby({ radar, nearby, avatar, open, onConnection }) {
  const { room, on, linked } = radar;
  const say = useSay();
  // One press takes someone's file, or connects with them.
  const [press] = useAction(async (peer) => {
    const offer = offerOf(radar, peer);
    if (offer) await nearby.accept(offer);
    else if (peer.link === "connected") onConnection();
    else if (peer.link === "asked") say(`Waiting for ${peer.name} to accept.`);
    else await nearby.connect(peer);
  });
  const copy = async () => {
    await navigator.clipboard.writeText(spaced(room));
    say("Code copied.");
  };
  return (
    <>
      <section className="panel half" id="receive">
        <h2>Receive a file</h2>
        <p className="meta">Ask the other person to scan this with their phone&apos;s camera. They need no account. On Send in Sharely they can also enter the code below.</p>
        {linked && <p className="note">You are connected, so your receive code is off. It works again once you leave. <a href="#connection">Open the connection</a></p>}
        <div className="scan" hidden={linked} data-on={on} data-room={room}>
          {room && open && <Qr id="receive-qr" text={`${location.origin}/l/nearby#${room}`} label="QR code to send a file to this browser" />}
          <p className="meta">Your receive code</p>
          <p className="room-code" id="my-code">{room && spaced(room)}</p>
          <ActionButton id="copy-code" className="ghost" action={copy}>Copy code</ActionButton>
        </div>
        <p className="note">The code is new each time you open Sharely.</p>
        {open && HERE_ONLY.test(location.hostname) && (
          <p className="note">This copy of Sharely runs on this computer only, so a phone cannot open the code. Another browser on this computer can.</p>
        )}
      </section>
      <section className="panel half" id="near-receive">
        <h2>Near you</h2>
        <p className="meta">Press someone to connect. Once they accept, you can both send and receive.</p>
        <Radar id="receive" radar={radar} avatar={avatar} onPress={press} />
        {!linked && <JoinConnection nearby={nearby} />}
      </section>
    </>
  );
}
