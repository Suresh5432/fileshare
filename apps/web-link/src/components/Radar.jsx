import { VISIBLE } from "../lib/nearby.js";
import { Avatar } from "./Avatar.jsx";
import { Segmented } from "./Segmented.jsx";
import { Toggle } from "./Toggle.jsx";

const MOST = 12;
/// Places around the middle, in percent: near ones first, and never two in one spot.
const PLACES = Array.from({ length: MOST }, (_, index) => {
  const outer = index >= 5;
  const angle = outer ? ((index - 5) / 7) * 2 * Math.PI - 1.2 : (index / 5) * 2 * Math.PI - 0.5;
  const far = outer ? 41 : 25;
  return { left: `${50 + far * Math.cos(angle)}%`, top: `${47 + far * Math.sin(angle)}%` };
});

const TEXT = {
  off: "Turned off. Nobody near you can find this browser.",
  joining: "Turning on…",
  lost: "The connection was lost. Trying again…",
};

/// The file someone offers this browser, if any.
export const offerOf = ({ offers }, { id }) => offers.find(({ peer }) => peer.id === id);

/// Who sees this browser, for each choice.
const SEEN_BY = {
  anyone: (me) => `People near you can see you as ${me}.`,
  contacts: (me) => `Only your friends, and contacts you added by account ID, can see you as ${me}. You see only them. Whoever scans your code on Receive can find you too.`,
  friends: (me) => `Only your friends can see you as ${me}. You see only them. Whoever scans your code on Receive can find you too.`,
};

/// Everyone nearby, around this browser, and the switch to be seen by them. Pressing one
/// is `onPress(peer)`; `isChosen(id)` says who is picked.
export function Radar({ id, radar, avatar, isChosen, onPress }) {
  const { peers, on, status, me, network, mode, visible, setVisible, wanted, setWanted } = radar;
  const shown = peers.slice(0, MOST);
  const count = peers.length === 1 ? "1 person or device near you" : `${peers.length} people and devices near you`;
  const looking = visible === "anyone" ? "Looking for people near you…" : visible === "contacts" ? "Looking for your contacts…" : "Looking for your friends…";
  return (
    <div className="form near" id={`${id}-radar`}>
      <div className="radar-field" data-on={on}>
        <i className="sweep" /><i /><i />
        <span className="radar-me"><Avatar number={avatar} name={me} /></span>
        {shown.map((peer, index) => {
          const { username, name, label, sending } = peer;
          const [what, says] = offerOf(radar, peer) ? ["Has a file", `Accept the file from ${name}`]
            : sending ? ["Sending…", `Sending to ${name}`]
              : peer.link === "asks" ? ["Asks you", `Accept the connection with ${name}`]
                : peer.link === "asked" ? ["Asking…", `Waiting for ${name} to accept`]
                  : peer.link === "connected" ? [`✓ ${name}`, `Connected with ${name}`] : [name, `Connect with ${name}`];
          const busy = sending || ["asks", "asked"].includes(peer.link) || what === "Has a file";
          return (
            <button key={peer.id} type="button" className={`blip${busy ? " asking" : ""}`} style={PLACES[index]} data-peer={name}
              data-link={peer.link} aria-pressed={isChosen?.(peer.id)} aria-label={says} title={says} onClick={() => onPress(peer)}>
              <Avatar number={peer.avatar} name={username ?? label} />
              <small>{what}</small>
            </button>
          );
        })}
      </div>
      <p className="meta radar-count" id={`${id}-count`}>
        {!on ? "" : peers.length === 0 ? `${looking} They need Sharely open on Receive or Send.` : `${count}${peers.length > MOST ? `, ${MOST} shown` : ""}`}
      </p>
      {on && mode === "anyone" && !network && <p className="note">This server cannot tell which network you are on, so only people who scan your code on Receive appear.</p>}
      <div className="see-me">
        <strong>Who can see you</strong>
        <Segmented label="Who can see you" choices={VISIBLE} value={visible} onChoose={setVisible} />
      </div>
      <Toggle id={`${id}-nearby`} label="Nearby sharing" checked={wanted} onChange={({ target }) => setWanted(target.checked)}
        note={<span id={`${id}-status`}>{on ? (mode === visible ? SEEN_BY[mode](me) : "This changes once the file on its way is done and you are not connected with anyone.") : TEXT[status]}</span>} />
    </div>
  );
}
