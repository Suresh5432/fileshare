import { Avatar } from "./Avatar.jsx";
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

/// Everyone nearby, around this browser, and the switch to be seen by them. With
/// `onChoose` each can be picked; `isChosen(id)` says who is.
export function Radar({ id, radar, avatar, isChosen, onChoose }) {
  const { peers, on, status, me, network, wanted, setWanted } = radar;
  const shown = peers.slice(0, MOST);
  const count = peers.length === 1 ? "1 person or device near you" : `${peers.length} people and devices near you`;
  return (
    <div className="form near" id={`${id}-radar`}>
      <div className="radar-field" data-on={on}>
        <i className="sweep" /><i /><i />
        <span className="radar-me"><Avatar number={avatar} name={me} /></span>
        {shown.map((peer, index) => {
          const { username, name, label, sending } = peer;
          const Tag = onChoose ? "button" : "span";
          return (
            <Tag key={peer.id} className={`blip${sending ? " asking" : ""}`} style={PLACES[index]} data-peer={name}
              {...(onChoose && { type: "button", "aria-pressed": isChosen(peer.id), "aria-label": `Send to ${name}`, onClick: () => onChoose(peer.id) })}>
              <Avatar number={peer.avatar} name={username ?? label} />
              <small>{sending ? "Waiting…" : name}</small>
            </Tag>
          );
        })}
      </div>
      <p className="meta radar-count" id={`${id}-count`}>
        {!on ? "" : peers.length === 0 ? "Looking for people near you… They need Sharely open on Receive or Send." : `${count}${peers.length > MOST ? `, ${MOST} shown` : ""}`}
      </p>
      {on && !network && <p className="note">This server cannot tell which network you are on, so only people who scan your code on Receive appear.</p>}
      <Toggle id={`${id}-nearby`} label="Nearby sharing" checked={wanted} onChange={({ target }) => setWanted(target.checked)}
        note={<span id={`${id}-status`}>{on ? `People near you can see you as ${me}.` : TEXT[status]}</span>} />
    </div>
  );
}
