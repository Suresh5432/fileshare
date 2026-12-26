import { useEffect, useState } from "react";
import { chatWith } from "../../lib/chat.js";
import { hasAnswer } from "../../lib/google.js";
import { ChatIcon } from "../Icons.jsx";
import { AddFriend } from "./AddFriend.jsx";
import { Chat } from "./Chat.jsx";
import { ChatList } from "./ChatList.jsx";
import { FindGroups } from "./FindGroups.jsx";
import { NewGroup } from "./NewGroup.jsx";

/// The chats, with the open one beside them (on a phone, in their place). `onOpen(key)`
/// goes to a chat, or to none.
export function Friends({ view, active, actions, onOpen, onSendTo }) {
  const { chat, people, id } = view;
  const who = chat && chatWith(view, chat.key, id?.user);
  // What stands in for the list: "friend", "group", "find" or nothing.
  const [pane, setPane] = useState(null);
  const back = () => setPane(null);
  // Google was asked from "Add a friend".
  useEffect(() => { if (hasAnswer()) setPane("friend"); }, []);
  // A notification leads here, as to an invitation, which is in the list.
  useEffect(() => {
    const shown = () => { if (location.hash === "#people") setPane(null); };
    window.addEventListener("sharely-open", shown);
    return () => window.removeEventListener("sharely-open", shown);
  }, []);
  return (
    <div className={`friends${who ? " chatting" : ""}`}>
      <section className="panel chat-list" id="people" aria-label="Chats">
        <ChatList view={view} open={chat?.key} hidden={pane !== null} actions={actions} onPane={setPane} onOpen={onOpen} onSendTo={onSendTo} />
        <AddFriend hidden={pane !== "friend"} open={view.open} people={people} me={view.login?.username} actions={actions} onClose={back} />
        <NewGroup people={people} hidden={pane !== "group"} actions={actions} onClose={back} onOpen={onOpen} onAddFriend={() => setPane("friend")} />
        <FindGroups hidden={pane !== "find"} actions={actions} onClose={back} onOpen={onOpen} />
      </section>
      {who ? <Chat key={chat.key} view={view} chat={chat} direct={view.direct === chat.key} who={who} active={active} actions={actions} onClose={() => onOpen(null)} /> : (
        <section className="panel chat-none"><ChatIcon /><h2>Your chats</h2><p className="meta">Choose a chat to read it, or start a group. Only the people in a chat can read it.</p></section>
      )}
    </div>
  );
}
