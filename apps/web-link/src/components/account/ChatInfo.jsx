import { useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { personName } from "../../lib/people.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { BackIcon } from "../Icons.jsx";
import { GroupPicture } from "./ChatList.jsx";
import { GroupSettings } from "./GroupSettings.jsx";

function Members({ group, view: { id, people }, actions }) {
  const say = useSay();
  const [adding, setAdding] = useState(false);
  const { name, owner, members } = group;
  const me = id?.user;
  const mine = owner === me;
  const missing = people.filter((one) => one.state === "friend" && !members.some((member) => member.user_id === one.user_id));
  return (
    <section className="members">
      <h3>{members.length === 1 ? "Only you" : `${members.length} people`}</h3>
      {members.map((one) => (
        <div key={one.user_id} className="member" data-member={personName(one)}>
          <Avatar number={one.avatar} name={personName(one)} />
          <span>{personName(one)}<small>{[one.user_id === me && "you", one.user_id === owner && "admin", !one.accepted && "has not joined yet"].filter(Boolean).join(" · ")}</small></span>
          {one.user_id !== me && one.username && !people.some((other) => other.user_id === one.user_id)
            && <ActionButton className="ghost befriend" aria-label={`Add ${one.username} as a friend`} action={() => actions.askPerson(one.username)}>Add friend</ActionButton>}
          {mine && one.user_id !== me && (
            <HoldButton className="ghost remove-member" aria-label={`Remove ${personName(one)} from ${name}`} action={() => actions.leaveGroup(group, one)}
              onArm={() => say(`Press again to remove ${personName(one)} from ${name}.`, false, "passing")}>Remove</HoldButton>
          )}
        </div>
      ))}
      {mine && <button type="button" className="ghost add-members" aria-expanded={adding} onClick={() => setAdding(!adding)}>{adding ? "Done" : "Add friends"}</button>}
      {mine && adding && (missing.length === 0
        ? <p className="note">All your friends are in this group.</p>
        : (
          <div className="choices" role="group" aria-label={`Add to ${name}`}>
            {missing.map((one) => (
              <ActionButton key={one.user_id} className="choice" action={() => actions.inviteToGroup(group, one)}>+ {personName(one)}</ActionButton>
            ))}
          </div>
        ))}
    </section>
  );
}

/// Who can join and write: the admin decides, the others are told.
function Rules({ group, mine, actions }) {
  const [change, busy] = useAction((settings) => actions.changeGroup(group, settings));
  if (mine) return <section className="group-rules"><h3>Who can join and write</h3><GroupSettings id="group" settings={group} busy={busy} onChange={change} /></section>;
  return <p className="meta">{[group.public ? "Public group: the admin's friends can join." : "Private group: the admin invites people.", group.admin_only && "Only the admin can send."].filter(Boolean).join(" ")}</p>;
}

/// About the friend or group of the open chat, in place of its messages.
export function ChatInfo({ chatKey, who, view, actions, onClose }) {
  const say = useSay();
  const group = view.groups.find((one) => `group:${one.group_id}` === chatKey);
  const contact = view.contacts.find(({ user }) => user === chatKey);
  const still = async () => {};
  return (
    <div className="chat-info" id="chat-about">
      <header className="chat-head">
        <button type="button" className="icon" aria-label="Back to the messages" onClick={onClose}><BackIcon /></button>
        <h2>{group ? "Group info" : "Friend info"}</h2>
      </header>
      <div className="chat-info-body">
        {group ? <GroupPicture className="large" /> : <Avatar className="large" number={who.avatar} name={who.name} />}
        <h3 className="chat-info-name">{who.name}</h3>
        {group && <Rules group={group} mine={group.owner === view.id?.user} actions={actions} />}
        {group && <Members group={group} view={view} actions={actions} />}
        <div className="chat-info-buttons">
          {contact && (
            <button type="button" className="ghost favourite" aria-pressed={Boolean(contact.favourite)} onClick={() => actions.favourContact(contact, !contact.favourite)}>
              {contact.favourite ? "♥ Favourite, kept at the top" : "♡ Make a favourite"}
            </button>
          )}
          {!group && (
            <ActionButton className="ghost" action={async () => {
              await navigator.clipboard.writeText(chatKey);
              say(`${who.name}'s account ID was copied.`, false, "passing");
            }}>Copy account ID</ActionButton>
          )}
          {contact && (
            <HoldButton className="ghost danger remove" action={() => actions.removeContact(contact, still)}
              onArm={() => say(`Press again to remove ${who.name}. This also deletes your chat, for both of you.`, false, "passing")}>Remove friend</HoldButton>
          )}
          {group && (group.owner === view.id?.user ? (
            <HoldButton className="ghost danger delete-group" action={() => actions.deleteGroup(group)}
              onArm={() => say(`Press again to delete ${who.name} and its chat, for everyone.`, false, "passing")}>Delete the group</HoldButton>
          ) : (
            <HoldButton className="ghost danger leave-group" action={() => actions.leaveGroup(group)}
              onArm={() => say(`Press again to leave ${who.name}.`, false, "passing")}>Leave the group</HoldButton>
          ))}
        </div>
      </div>
    </div>
  );
}
