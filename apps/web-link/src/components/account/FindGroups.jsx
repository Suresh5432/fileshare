import { useEffect, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";
import { BackIcon } from "../Icons.jsx";
import { Search } from "../Search.jsx";
import { GroupPicture } from "./ChatList.jsx";

const PAUSE = 250;

/// Public groups to join, in place of the list of chats.
export function FindGroups({ hidden, actions, onClose, onOpen }) {
  const say = useSay();
  const [wanted, setWanted] = useState("");
  const [found, setFound] = useState(null);
  useEffect(() => {
    if (hidden) return undefined;
    let over = false;
    // Not at every letter.
    const timer = setTimeout(async () => {
      try {
        const groups = await actions.findGroups(wanted);
        if (!over) setFound(groups);
      } catch (error) {
        if (!over) say(error.message, true);
      }
    }, PAUSE);
    return () => {
      over = true;
      clearTimeout(timer);
    };
  }, [hidden, wanted, actions, say]);
  return (
    <div className="pane" hidden={hidden}>
      <header className="pane-head">
        <button type="button" className="icon" aria-label="Back to the chats" onClick={onClose}><BackIcon /></button>
        <div><h2>Public groups</h2><p className="meta">From your friends, to join</p></div>
      </header>
      <Search label="Search public groups" onSearch={setWanted} />
      <div className="pane-body">
        <ul id="public-groups" className="chat-rows">
          {found?.map((group) => (
            <li key={group.group_id} className="chat-row public-group">
              <GroupPicture />
              <strong>{group.name}</strong>
              <span className="preview">{[group.members === 1 ? "1 person" : `${group.members} people`, group.admin && `admin ${group.admin}`].filter(Boolean).join(" · ")}</span>
              <ActionButton className="accept" aria-label={`Join ${group.name}`} action={async () => {
                await actions.joinGroup(group);
                onClose();
                onOpen(`group:${group.group_id}`);
              }}>Join</ActionButton>
            </li>
          ))}
        </ul>
        {found?.length === 0 && <p className="empty">{wanted.trim() ? "No public group by that name." : "None of your friends has a public group to join yet."}</p>}
        <p className="note padded">The people in a public group see your username, and you see theirs.</p>
      </div>
    </div>
  );
}
