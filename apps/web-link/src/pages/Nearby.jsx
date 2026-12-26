import { useEffect, useRef, useState } from "react";
import { Avatar, ProfileLink } from "../components/Avatar.jsx";
import { AutoSave } from "../components/AutoSave.jsx";
import { ActionButton } from "../components/ActionButton.jsx";
import { Form } from "../components/Form.jsx";
import { DevicesIcon } from "../components/Icons.jsx";
import { Qr } from "../components/Qr.jsx";
import { Row, Rows } from "../components/Rows.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Dropzone, Picked } from "../components/account/SendFile.jsx";
import { RecentTransfers, TransferCard } from "../components/account/Transfers.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { SayProvider, useMessages } from "../hooks/useMessages.jsx";
import { useNearby } from "../hooks/useNearby.js";
import { formatBytes } from "../lib/sharely-link-core.js";
import { newRoom, readRoom } from "../lib/nearby.js";

const MODES = { anyone: "Anyone nearby", known: "My friends", room: "Room code" };
const ABOUT = {
  anyone: "Shows everyone who has this page open on the same Wi-Fi or internet connection. On a shared network, people you do not know can see you too, by your username if you are signed in.",
  known: "Shows only your own devices and your friends, wherever they are. Nobody else sees you.",
  room: "Both of you type the same code. It also works when you are on different networks.",
};
/// Who someone in the list is, in words.
function about({ kind, username, friend, device }) {
  const who = kind === "own" ? "Your device" : kind === "contact" || friend === "friend" ? "Friend"
    : friend === "asked" ? "Friend request sent" : friend === "asks" ? "Wants to be your friend"
      : username ? "Not your friend yet" : "Not signed in";
  return device ? `${who} · ${device}` : who;
}

const AddFriend = ({ person: { username, friend }, nearby, ...rest }) => (
  <ActionButton {...rest} action={() => nearby.befriend(username)}>{friend === "asks" ? "Accept friend" : "Add friend"}</ActionButton>
);

/// People a file just went to or came from, to add with one press.
const Met = ({ met, nearby }) => met.length > 0 && (
  <section className="panel" id="met" aria-live="polite">
    <h2>Add as a friend?</h2>
    <p className="meta">Friends can send each other files at any time, not only while both are here.</p>
    <Rows still>
      {met.map((one) => (
        <Row key={one.username} picture={<Avatar number={one.avatar} name={one.username} />} text={<><strong>{one.username}</strong><small>{one.friend === "asked" ? "Friend request sent. They have to accept it."
          : one.friend === "asks" ? "wants to be your friend" : "You just shared a file"}</small></>}>
          {() => (
            <>
              {one.friend !== "asked" && <AddFriend className="befriend" person={one} nearby={nearby} />}
              <button type="button" className="ghost" onClick={() => nearby.forget(one)}>{one.friend === "asked" ? "OK" : "Not now"}</button>
            </>
          )}
        </Row>
      ))}
    </Rows>
  </section>
);

function Room({ room, onRoom }) {
  const typed = useRef(null);
  const join = async () => {
    const code = readRoom(typed.current.value);
    if (!code) throw new Error("A room code is 6 letters and numbers, without I, O, 0 or 1.");
    typed.current.value = "";
    onRoom(code);
  };
  return (
    <div className="room">
      <div>
        <p className="meta">Your room code</p>
        <p id="room-code" className="room-code">{room}</p>
        <Form id="room-form" buttonId="join-room" button="Join" action={join}>
          <label htmlFor="room">Or type the other person's code</label>
          <input id="room" ref={typed} autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={8} />
        </Form>
      </div>
      <Qr id="room-qr" text={`${location.origin}/l/nearby#${room}`} label="Room as a QR code, to scan with a phone" />
    </div>
  );
}

const Offers = ({ offers, nearby }) => offers.length > 0 && (
  <section className="panel" id="offers" aria-live="polite">
    <h2>Someone wants to send you a file</h2>
    <p className="meta">Accept only files you expect.</p>
    <Rows still>
      {offers.map((offer) => (
        <Row key={offer.id} picture={offer.peer.username && <Avatar number={offer.peer.avatar} name={offer.peer.username} />} text={<><strong>{offer.file.name}</strong><small>{formatBytes(offer.file.size)} from {offer.name}{offer.verified ? "" : " · not verified"}</small></>}>
          {() => (
            <>
              <ActionButton className="accept" action={() => nearby.accept(offer)}>Accept</ActionButton>
              <ActionButton className="ghost decline" action={() => nearby.decline(offer)}>Decline</ActionButton>
            </>
          )}
        </Row>
      ))}
    </Rows>
  </section>
);

const STATUS = { off: "Not visible to anyone", joining: "Connecting…", on: "Looking for others…", lost: "The connection was lost. Trying again…" };

function People({ signedIn, state, mode, file, nearby }) {
  const { peers, status, network } = state;
  const blind = mode === "anyone" && status === "on" && !network;
  return (
    <section className="panel" id="nearby-people">
      <div className="panel-head">
        <div>
          <h2>Who is here</h2>
          <p className="meta" id="nearby-status">{status === "on" && peers.length > 0 ? "Choose who gets the file." : STATUS[status]}</p>
        </div>
        {state.me && <span className="pill" id="nearby-me">You are {state.me}</span>}
      </div>
      {blind && <p className="note">This server cannot tell which network you are on. Use a room code instead.</p>}
      {peers.length === 0 && (
        <div className="radar"><DevicesIcon /><p className="note">Open <strong>{location.host}/l/nearby</strong> on the other device{mode === "room" ? " and enter the code" : ""}.</p></div>
      )}
      <Rows still id="nearby-list">
        {peers.map((peer) => (
          <Row key={peer.id} picture={peer.username && <Avatar number={peer.avatar} name={peer.username} />} text={<><strong>{peer.name}</strong><small>{peer.sending ? "Waiting for an answer, or sending…" : about(peer)}</small></>}>
            {() => (
              <>
                <ActionButton className="send-nearby" hidden={Boolean(peer.sending)} action={() => nearby.send(peer, file)}>Send</ActionButton>
                {signedIn && peer.username && peer.kind === "stranger" && !["friend", "asked"].includes(peer.friend) && !peer.sending
                  && <AddFriend className="ghost befriend" person={peer} nearby={nearby} />}
                {peer.sending && <button type="button" className="ghost" onClick={peer.sending}>Cancel</button>}
              </>
            )}
          </Row>
        ))}
      </Rows>
    </section>
  );
}

function Finder({ signedIn, state, transfers, nearby }) {
  const [asked] = useState(() => readRoom(location.hash.slice(1)));
  const [mode, setMode] = useState(asked ? "room" : "anyone");
  const [room, setRoom] = useState(() => asked ?? newRoom());
  const input = useRef(null);
  const [file, setFile] = useState(null);
  const useless = mode === "known" && !signedIn;
  useEffect(() => {
    if (useless) nearby.leave();
    else nearby.join({ mode, room: mode === "room" ? room : null });
  }, [nearby, mode, room, useless]);
  return (
    <div className="views">
      <Offers offers={state.offers} nearby={nearby} />
      <TransferCard transfers={transfers} />
      <Met met={state.met} nearby={nearby} />
      <section className="panel" id="nearby-how">
        <Segmented label="Who can see you" choices={MODES} value={mode} onChoose={setMode} />
        <p className="meta" id="nearby-about">{ABOUT[mode]}</p>
        {useless && <p className="note"><a href="/l/dashboard">Sign in</a> to find your devices and friends.</p>}
        {mode === "room" && <Room room={room} onRoom={setRoom} />}
        {signedIn && <AutoSave />}
      </section>
      <section className="panel half" id="nearby-file">
        <h2>Send a file</h2>
        <p className="meta">Only needed on the device that sends.</p>
        <div className="form">
          <Dropzone input={input} onPick={setFile} />
          <Picked file={file} />
        </div>
      </section>
      <div className="half-slot"><People signedIn={signedIn} state={state} mode={mode} file={file} nearby={nearby} /></div>
      <RecentTransfers transfers={transfers} />
      <p className="note">You are visible only while this page is open, and nothing is saved before you accept it. Files are encrypted, and go straight between the two browsers where possible.</p>
    </div>
  );
}

export default function Nearby() {
  const messages = useMessages();
  const { signedIn, about, state, transfers, nearby } = useNearby(messages.say);
  return (
    <SayProvider say={messages.say}>
      <header className="topbar">
        <a className="brand" href="/">Sharely</a>
        <h1>Nearby</h1>
        <div className="nav-actions">
          <ThemeToggle />
          {signedIn && <ProfileLink avatar={about.avatar} name={about.username} />}
          <a className="button ghost" href="/l/dashboard">{signedIn ? "Your account" : "Sign in"}</a>
        </div>
      </header>
      <main id="app">
        <Toasts messages={messages} />
        {/* Whether there is an account decides who can be found, so it is read first. */}
        <div id="nearby">
          {signedIn === undefined ? <p className="note">Opening…</p>
            : <Finder signedIn={signedIn} state={state} transfers={transfers} nearby={nearby} />}
        </div>
      </main>
    </SayProvider>
  );
}
