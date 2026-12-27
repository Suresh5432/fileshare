import { useAction } from "../../hooks/useAction.js";
import { useChatPrefs } from "../../hooks/useChatPrefs.js";
import { startAnew } from "../../lib/autosave.js";
import { LOOKS, SIZES, setChatPrefs } from "../../lib/chat-prefs.js";
import { personName } from "../../lib/people.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { BackIcon } from "../Icons.jsx";
import { Segmented } from "../Segmented.jsx";
import { Toggle } from "../Toggle.jsx";

/// How chats look and what others are shown, in place of the open chat's messages.
export function ChatSettings({ shown, blocked = [], actions, onClose }) {
  const [change, busy] = useAction(actions.setShown);
  const prefs = useChatPrefs();
  const toggle = (name) => ({ checked: prefs[name], onChange: ({ target }) => setChatPrefs({ [name]: target.checked }) });
  return (
    <div className="chat-info" id="chat-settings">
      <header className="chat-head">
        <button type="button" className="icon" aria-label="Back to the messages" onClick={onClose}><BackIcon /></button>
        <h2>Chat settings</h2>
      </header>
      <div className="chat-info-body form settings">
        <p className="meta">These apply to all your chats.</p>
        <h3>Privacy</h3>
        <Toggle id="show-seen" label="Show when I have seen messages" note="If you switch this off, you do not see it from others either."
          checked={shown.seen} disabled={busy} onChange={({ target }) => change({ seen: target.checked })} />
        <Toggle id="show-online" label="Show when I am online" note="Friends see “Online” or when you last were. Off, you do not see theirs either."
          checked={shown.online} disabled={busy} onChange={({ target }) => change({ online: target.checked })} />
        <h3>Blocked people</h3>
        {blocked.length === 0 && <p className="meta">Nobody. You can block someone from the three dots of their chat.</p>}
        <ul className="found-contacts" id="blocked-people" hidden={blocked.length === 0}>
          {blocked.map((one) => (
            <li key={one.user_id}>
              <Avatar number={one.avatar} name={personName(one)} />
              <span><strong>{personName(one)}</strong></span>
              <ActionButton className="ghost" aria-label={`Unblock ${personName(one)}`} action={() => actions.setBlocked(one, false)}>Unblock</ActionButton>
            </li>
          ))}
        </ul>
        <h3>In this browser</h3>
        <Toggle id="chat-files" label="Save files automatically" checked={prefs.files} onChange={({ target }) => {
          // What already waits still asks.
          if (target.checked) startAnew();
          setChatPrefs({ files: target.checked });
          if (target.checked) actions.look().catch(() => {});
        }} note="New files from friends and groups go to your downloads while Sharely is open. Files over 1 GB, and those from people you only know from a public group, ask first." />
        <div className="setting"><span>Text size</span><Segmented label="Text size" choices={SIZES} value={prefs.size} onChoose={(size) => setChatPrefs({ size })} /></div>
        <div className="setting"><span>Background</span><Segmented label="Background" choices={LOOKS} value={prefs.look} onChoose={(look) => setChatPrefs({ look })} /></div>
        <Toggle id="chat-enter" label="Enter sends the message" note="Off, Enter starts a new line, and Ctrl and Enter send." {...toggle("enter")} />
        <Toggle id="chat-sound" label="Sound for new messages" note="Not while you are reading that chat." {...toggle("sound")} />
        <Toggle id="chat-words" label="Show the message in notifications" note="Off, they only say who wrote." {...toggle("words")} />
      </div>
    </div>
  );
}
