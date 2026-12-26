import { useRef, useState } from "react";
import { personName } from "../../lib/people.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { Avatar } from "../Avatar.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { Form } from "../Form.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { ChatButton } from "./ChatButton.jsx";
import { Menu } from "../Menu.jsx";
import { Row, Rows } from "../Rows.jsx";

/// Who is in a group, in words: those who joined, then those who have not yet.
function membersText({ members }, me) {
  const names = (accepted) => members.filter((one) => one.accepted === accepted)
    .map((one) => (one.user_id === me ? "you" : personName(one))).join(", ");
  const waiting = names(false);
  return `${names(true)}${waiting ? ` · invited: ${waiting}` : ""}`;
}

/// Everyone in a group. Its owner can take each of them out, and add friends.
function Members({ group, me, friends, actions }) {
  const say = useSay();
  const [adding, setAdding] = useState(false);
  const { name, owner, members } = group;
  const mine = owner === me;
  const missing = friends.filter((one) => !members.some((member) => member.user_id === one.user_id));
  return (
    <div className="members">
      {members.map((one) => (
        <div key={one.user_id} className="member" data-member={personName(one)}>
          <Avatar className="small" number={one.avatar} name={personName(one)} />
          <span>{personName(one)}<small>{[one.user_id === me && "you", one.user_id === owner && "owner", !one.accepted && "has not joined yet"].filter(Boolean).join(" · ")}</small></span>
          {mine && one.user_id !== me && (
            <HoldButton className="ghost remove-member" aria-label={`Remove ${personName(one)} from ${name}`} action={() => actions.leaveGroup(group, one)}
              onArm={() => say(`Press again to remove ${personName(one)} from ${name}.`, false, "passing")}>Remove</HoldButton>
          )}
        </div>
      ))}
      {mine && <button type="button" className="ghost add-members" aria-expanded={adding} onClick={() => setAdding(!adding)}>{adding ? "Done" : "Add friends"}</button>}
      {mine && adding && (missing.length === 0
        ? <p className="note">All your friends are in this group. Add more under Friends.</p>
        : (
          <div className="choices" role="group" aria-label={`Add to ${name}`}>
            {missing.map((one) => (
              <ActionButton key={one.user_id} className="choice" action={() => actions.inviteToGroup(group, one)}>+ {personName(one)}</ActionButton>
            ))}
          </div>
        ))}
    </div>
  );
}

function Group({ group, chat, isOpen, me, people, friends, actions, onSendTo }) {
  const { group_id: id, name, owner, accepted, members } = group;
  if (!accepted) {
    return (
      <Row data-group={name} text={<><strong>{name}</strong><small>{personName(members.find((one) => one.user_id === owner))} invites you · {membersText(group, me)}</small></>}>
        {() => (
          <>
            <ActionButton className="accept" action={() => actions.joinGroup(group)}>Join</ActionButton>
            <ActionButton className="ghost decline" action={() => actions.leaveGroup(group)}>Decline</ActionButton>
          </>
        )}
      </Row>
    );
  }
  const others = members.filter((one) => one.user_id !== me);
  const mine = owner === me;
  // Fellow members can become friends too.
  const strangers = others.filter((one) => one.username && !people.some((other) => other.user_id === one.user_id))
    .map((one) => ({ label: `Add ${one.username} as a friend`, action: () => actions.askPerson(one.username) }));
  return (
    <Row data-group={name} text={<><strong>{name}</strong><small>{members.length === 1 ? "Only you" : `${members.length} people`}</small></>}>
      {() => (
        <>
          {chat && <ChatButton id={`group:${id}`} name={name} chat={chat} isOpen={isOpen} actions={actions} />}
          <button type="button" className="send-group ghost" disabled={!others.some((one) => one.accepted)} onClick={() => onSendTo(`group:${id}`)}>Send a file</button>
          <Menu label={`More for ${name}`} items={mine ? [
            ...strangers,
            { label: "Delete the group", danger: true, action: () => actions.deleteGroup(group) },
          ] : [...strangers, { label: "Leave the group", danger: true, action: () => actions.leaveGroup(group) }]} />
          <Members group={group} me={me} friends={friends} actions={actions} />
        </>
      )}
    </Row>
  );
}

export function Groups({ view: { id, people, groups, chats, chat }, actions, onSendTo }) {
  const name = useRef(null);
  const [chosen, setChosen] = useState([]);
  const friends = people.filter(({ state }) => state === "friend");
  const toggle = (user) => setChosen((now) => (now.includes(user) ? now.filter((one) => one !== user) : [...now, user]));
  const create = async () => {
    const members = chosen.filter((user) => friends.some((one) => one.user_id === user));
    if (members.length === 0) throw new Error("Choose at least one person for the group.");
    await actions.createGroup(name.current.value, members);
    name.current.value = "";
    setChosen([]);
  };
  return (
    <section className="panel half" id="groups-view">
      <h2>Groups</h2>
      <p className="meta">Chat with everyone in a group, and send them all a file at once.</p>
      <Rows id="groups" still>
        {groups.map((group) => (
          <Group key={group.group_id} group={group} chat={chats[`group:${group.group_id}`] ?? { unread: 0 }} isOpen={chat?.key === `group:${group.group_id}`} me={id?.user} people={people} friends={friends} actions={actions} onSendTo={onSendTo} />
        ))}
      </Rows>
      {friends.length === 0 ? <p className="empty">Add a friend first. Once they accept, you can start a group with them.</p> : (
        <Form id="group-form" buttonId="create-group" button="Create group" action={create}>
          <label htmlFor="group-name">New group</label>
          <input id="group-name" ref={name} autoComplete="off" maxLength={60} placeholder="Family, Team, Trip…" />
          <div className="choices" role="group" aria-label="Who is in it">
            {friends.map((one) => (
              <button key={one.user_id} type="button" className="choice" aria-pressed={chosen.includes(one.user_id)} onClick={() => toggle(one.user_id)}>{personName(one)}</button>
            ))}
          </div>
        </Form>
      )}
    </section>
  );
}
