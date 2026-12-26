import { formatBytes } from "../lib/sharely-link-core.js";
import { ActionButton } from "./ActionButton.jsx";
import { Avatar } from "./Avatar.jsx";
import { Row, Rows } from "./Rows.jsx";

/// Files that people nearby want to send here.
export const Offers = ({ offers, nearby }) => offers.length > 0 && (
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

export const AddFriend = ({ person: { username, friend }, nearby, ...rest }) => (
  <ActionButton {...rest} action={() => nearby.befriend(username)}>{friend === "asks" ? "Accept friend" : "Add friend"}</ActionButton>
);

/// People a file just went to or came from, to add with one press.
export const Met = ({ met, nearby }) => met.length > 0 && (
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
