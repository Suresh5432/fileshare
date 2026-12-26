import { useAction } from "../../hooks/useAction.js";
import { Toggle } from "../Toggle.jsx";

export function ChatSettings({ shown, actions }) {
  const [change, busy] = useAction(actions.setShown);
  return (
    <section className="panel half" id="chat-settings">
      <h2>Chats</h2>
      <p className="meta">✓ means sent, and ✓✓ in blue means seen. In a group, everyone has seen it.</p>
      <div className="form">
        <Toggle id="show-seen" label="Show when I have seen messages" note="If you switch this off, you do not see it from others either."
          checked={shown.seen} disabled={busy} onChange={({ target }) => change({ seen: target.checked })} />
        <Toggle id="show-online" label="Show when I am online" note="Friends see “Online” or when you last were. Off, you do not see theirs either."
          checked={shown.online} disabled={busy} onChange={({ target }) => change({ online: target.checked })} />
      </div>
    </section>
  );
}
