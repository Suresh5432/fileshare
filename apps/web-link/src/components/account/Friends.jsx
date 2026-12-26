import { chatWith } from "../../lib/chat.js";
import { Chat } from "./Chat.jsx";
import { Contacts } from "./Contacts.jsx";
import { Groups } from "./Groups.jsx";

/// Friends and groups, with the open chat beside them (on a phone, in their place).
export function Friends({ view, active, actions, onSendTo }) {
  const { chat, chats, contacts, people, inbox, id } = view;
  const who = chat && chatWith(view, chat.key, id?.user);
  return (
    <div className={`friends${who ? " chatting" : ""}`}>
      <div className="friends-lists">
        <Contacts contacts={contacts} people={people} chats={chats} open={chat?.key} actions={actions} onSendTo={onSendTo} />
        <Groups view={view} actions={actions} onSendTo={onSendTo} />
      </div>
      {who && <Chat key={chat.key} chat={chat} direct={view.direct === chat.key} who={who} inbox={inbox} active={active} actions={actions} onClose={actions.closeChat} />}
    </div>
  );
}
