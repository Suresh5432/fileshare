import { useState } from "react";
import { ago } from "../../lib/format.js";
import { wordsOf } from "../../lib/chat.js";
import { isBlocked, personName } from "../../lib/people.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { AddPersonIcon, AttachIcon, GlobeIcon, GroupIcon, Tick, Ticks } from "../Icons.jsx";
import { useChatPrefs } from "../../hooks/useChatPrefs.js";
import { Row, Rows } from "../Rows.jsx";
import { Search } from "../Search.jsx";
import { Contacts } from "./Contacts.jsx";

const SHOWN = [["all", "All"], ["unread", "Unread"], ["groups", "Groups"]];

/// Friends and joined groups as chats: favourites first, then whoever wrote last.
function chatsOf({ people, groups, contacts, chats }) {
  const of = (key) => ({ key, href: `#people/${key}`, unread: 0, ...chats[key] });
  return [
    ...people.filter(({ state }) => state === "friend").map((one) => {
      const contact = contacts.find(({ user }) => user === one.user_id);
      return { ...of(one.user_id), name: contact?.name ?? personName(one), avatar: one.avatar, favourite: Boolean(contact?.favourite) };
    }),
    ...groups.filter(({ accepted }) => accepted).map((group) => ({ ...of(`group:${group.group_id}`), name: group.name, group })),
  ].sort((a, b) => (b.favourite ?? false) - (a.favourite ?? false) || (b.last?.at ?? 0) - (a.last?.at ?? 0) || a.name.localeCompare(b.name));
}

/// The last message in one line.
function Preview({ last, seen, group }) {
  if (!last) return <span className="preview">{group ? "Say hello to the group" : "Say hello, or send a file"}</span>;
  const from = group && !last.mine && group.members.find((one) => one.user_id === last.sender);
  return (
    <span className="preview">
      {last.mine && !last.state && !last.deleted && (last.id <= seen ? <span className="seen" title="Seen"><Ticks /></span> : <Tick />)}
      {from && `${personName(from)}: `}
      {last.file && <AttachIcon />}
      {last.deleted ? "Message deleted" : wordsOf(last) ?? last.file?.name ?? "From before this browser joined"}
    </span>
  );
}

export function GroupPicture({ className = "" }) {
  return <span className={`avatar group-picture ${className}`} aria-hidden="true"><GroupIcon /></span>;
}

const ChatRow = ({ chat: { key, href, name, avatar, group, favourite, unread, last, seen }, isOpen, isMuted, blocked }) => (
  <li data-chat={key}>
    <a className="chat-row" href={href} aria-current={isOpen ? "true" : undefined}>
      {group ? <GroupPicture /> : <Avatar number={avatar} name={name} />}
      <strong>{name}{favourite && <span className="pinned" title="Favourite"> ♥</span>}{isMuted && <span className="muted-chat" title="Muted"> · muted</span>}{blocked && <span className="muted-chat"> · blocked</span>}</strong>
      <time className={unread > 0 ? "fresh" : undefined}>{last ? ago(new Date(last.at * 1000)) : ""}</time>
      <Preview last={last} seen={seen} group={group} />
      {unread > 0 && <span className="count" aria-label={`${unread} unread`}>{unread > 99 ? "99+" : unread}</span>}
    </a>
  </li>
);

/// Who asks to be a friend or invites to a group, and who has not answered yet.
const Requests = ({ people, groups, actions, onOpen }) => (
  <Rows id="requests" still>
    {people.filter(({ state }) => state !== "friend").map((person) => (
      <Row key={person.user_id} data-person={personName(person)} picture={<Avatar number={person.avatar} name={personName(person)} />} text={
        <><strong>{personName(person)}</strong><small>{person.state === "asks" ? "wants to be your friend" : "has not accepted yet"}</small></>}>
        {(fold) => (
          <>
            {person.state === "asks" && <ActionButton className="accept" action={() => actions.acceptPerson(person)}>Accept</ActionButton>}
            <ActionButton className="ghost decline" action={() => actions.dropPerson(person, fold)}>{person.state === "asks" ? "Decline" : "Cancel"}</ActionButton>
          </>
        )}
      </Row>
    ))}
    {groups.filter(({ accepted }) => !accepted).map((group) => (
      <Row key={group.group_id} picture={<GroupPicture />} text={
        <><strong>{group.name}</strong><small>{personName(group.members.find((one) => one.user_id === group.owner))} invites you · {group.members.length} people</small></>}>
        {() => (
          <>
            <ActionButton className="accept" action={async () => {
              await actions.joinGroup(group);
              onOpen(`group:${group.group_id}`);
            }}>Join</ActionButton>
            <ActionButton className="ghost decline" action={() => actions.leaveGroup(group)}>Decline</ActionButton>
          </>
        )}
      </Row>
    ))}
  </Rows>
);

/// Every chat, with what was said last. `onPane` opens what adds a friend or a group.
export function ChatList({ view, open, hidden, actions, onPane, onOpen, onSendTo }) {
  const { contacts, people, groups } = view;
  const { muted } = useChatPrefs();
  const [wanted, setWanted] = useState("");
  const [shown, setShown] = useState("all");
  const sought = wanted.trim().toLowerCase();
  const all = chatsOf(view);
  const found = all.filter(({ name, unread, group }) => name.toLowerCase().includes(sought)
    && (shown === "all" || (shown === "unread" ? unread > 0 : group)));
  // Someone added by a code is no friend yet: files can be sent, but not messages.
  const others = contacts.filter(({ user }) => !people.some((one) => one.state === "friend" && one.user_id === user));
  return (
    <div className="pane" hidden={hidden}>
      <header className="pane-head">
        <h2>Chats</h2>
        <button type="button" id="find-groups" className="icon" aria-label="Find public groups" title="Find public groups" onClick={() => onPane("find")}><GlobeIcon /></button>
        <button type="button" id="new-group" className="icon" aria-label="New group" title="New group" onClick={() => onPane("group")}><GroupIcon /></button>
        <button type="button" id="new-friend" className="icon" aria-label="Add a friend" title="Add a friend" onClick={() => onPane("friend")}><AddPersonIcon /></button>
      </header>
      <Search label="Search chats" onSearch={setWanted} />
      <div className="chips" role="group" aria-label="Which chats to show">
        {SHOWN.map(([id, label]) => <button key={id} type="button" aria-pressed={shown === id} onClick={() => setShown(id)}>{label}</button>)}
      </div>
      <div className="pane-body">
        <Requests people={people} groups={groups} actions={actions} onOpen={onOpen} />
        <ul id="chats" className="chat-rows">{found.map((chat) => <ChatRow key={chat.key} chat={chat} isOpen={open === chat.key} isMuted={muted.includes(chat.key)} blocked={isBlocked(view, chat.key)} />)}</ul>
        {found.length === 0 && all.length > 0 && <p className="empty">{sought ? "Nobody by that name." : shown === "unread" ? "You have read everything." : "No groups yet."}</p>}
        {all.length === 0 && (
          <div className="pane-empty">
            <p className="meta">Add a friend once, then chat and send each other files whenever you like.</p>
            <button type="button" onClick={() => onPane("friend")}>Add a friend</button>
          </div>
        )}
        <Contacts contacts={others} wanted={shown === "all" ? sought : null} actions={actions} onSendTo={onSendTo} />
      </div>
    </div>
  );
}
