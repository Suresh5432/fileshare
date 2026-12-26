import { ActionButton } from "../ActionButton.jsx";

/// Opens a chat, and says how much of it is unread.
export const ChatButton = ({ id, name, chat: { unread }, isOpen, actions }) => (
  <ActionButton className="chat-with" aria-current={isOpen ? "true" : undefined}
    aria-label={unread > 0 ? `Chat with ${name}, ${unread} unread` : `Chat with ${name}`} action={() => actions.openChat(id)}>
    Chat{unread > 0 && <span className="count">{unread > 99 ? "99+" : unread}</span>}
  </ActionButton>
);
