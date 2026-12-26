import { useRef, useState } from "react";
import { personName } from "../../lib/people.js";
import { useAction } from "../../hooks/useAction.js";
import { Avatar } from "../Avatar.jsx";
import { BackIcon, ForwardIcon, Tick } from "../Icons.jsx";
import { Search } from "../Search.jsx";
import { GroupPicture } from "./ChatList.jsx";

/// A new group, in place of the list of chats: first who is in it, then its name.
export function NewGroup({ people, hidden, actions, onClose, onOpen, onAddFriend }) {
  const name = useRef(null);
  const [chosen, setChosen] = useState([]);
  const [naming, setNaming] = useState(false);
  const [wanted, setWanted] = useState("");
  const friends = people.filter(({ state }) => state === "friend");
  const members = friends.filter((one) => chosen.includes(one.user_id));
  const toggle = (user) => setChosen((now) => (now.includes(user) ? now.filter((one) => one !== user) : [...now, user]));
  const found = friends.filter((one) => personName(one).toLowerCase().includes(wanted.trim().toLowerCase()));
  const close = () => {
    setChosen([]);
    setNaming(false);
    name.current.value = "";
    onClose();
  };
  const [create, busy] = useAction(async () => {
    const id = await actions.createGroup(name.current.value, members.map((one) => one.user_id));
    close();
    onOpen(`group:${id}`);
  });
  const next = () => {
    setNaming(true);
    // Once it is shown.
    requestAnimationFrame(() => name.current?.focus());
  };
  return (
    <div className="pane" hidden={hidden}>
      <header className="pane-head">
        <button type="button" className="icon" aria-label={naming ? "Back to choosing members" : "Back to the chats"} onClick={naming ? () => setNaming(false) : close}><BackIcon /></button>
        <div><h2>New group</h2><p className="meta">{naming ? "Give it a name" : members.length > 0 ? `${members.length} of ${friends.length} chosen` : "Choose who is in it"}</p></div>
      </header>
      {members.length > 0 && (
        <ul className="chosen" aria-label="Chosen">
          {members.map((one) => (
            <li key={one.user_id}>
              <button type="button" aria-label={`Leave out ${personName(one)}`} onClick={() => toggle(one.user_id)}>
                <Avatar number={one.avatar} name={personName(one)} /><small>{personName(one)}</small><i aria-hidden="true">×</i>
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="pane-body" hidden={naming}>
        {friends.length === 0 ? (
          <div className="pane-empty"><p className="meta">Add a friend first. Once they accept, you can start a group with them.</p><button type="button" onClick={onAddFriend}>Add a friend</button></div>
        ) : (
          <>
            <Search label="Search friends" onSearch={setWanted} />
            <ul id="group-people" className="chat-rows">
              {found.map((one) => (
                <li key={one.user_id}>
                  <button type="button" className="chat-row choice" aria-pressed={chosen.includes(one.user_id)} onClick={() => toggle(one.user_id)}>
                    <Avatar number={one.avatar} name={personName(one)} /><strong>{personName(one)}</strong><span className="tick"><Tick /></span>
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}
      </div>
      {!naming && members.length > 0 && <button type="button" id="group-next" className="round" aria-label="Next: name the group" onClick={next}><ForwardIcon /></button>}
      <form id="group-form" className="pane-body padded form" hidden={!naming} noValidate onSubmit={(event) => { event.preventDefault(); create(); }}>
        <GroupPicture className="large" />
        <label htmlFor="group-name">Group name</label>
        <input id="group-name" ref={name} autoComplete="off" maxLength={60} placeholder="Family, Team, Trip…" />
        <p className="note">Everyone you chose gets an invitation, and is in once they accept.</p>
        <button id="create-group" type="submit" disabled={busy || members.length === 0}>Create group</button>
      </form>
    </div>
  );
}
