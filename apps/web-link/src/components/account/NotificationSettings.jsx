import { useEffect, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { canNotify, notifies, onChoice, setWants, wants } from "../../lib/notify.js";
import { Toggle } from "../Toggle.jsx";

const CHOICES = [
  ["system", "Pop-ups on your computer or phone", "When you are in another tab or app. Sharely has to stay open in a tab."],
  ["cards", "Cards on this page", "They show at the top for a moment."],
  ["messages", "Messages"],
  ["files", "Files sent and received"],
  ["people", "Friend requests and groups"],
];
const state = () => Object.fromEntries(CHOICES.map(([name]) => [name, name === "system" ? notifies() : wants(name)]));

/// What may interrupt. Everything is listed under the bell either way.
export function NotificationSettings() {
  // Read once the page runs: the built HTML knows no visitor.
  const [on, setOn] = useState(null);
  useEffect(() => {
    const look = () => setOn(state());
    look();
    return onChoice(look);
  }, []);
  const [change] = useAction(setWants);
  return (
    <section className="panel half" id="notification-settings">
      <h2>Notifications</h2>
      <p className="meta">What you switch off is still listed under the bell.</p>
      <div className="form">
        {CHOICES.filter(([name]) => name !== "system" || (on && canNotify())).map(([name, label, note]) => (
          <Toggle key={name} id={`notify-${name}`} label={label} note={note} checked={on?.[name] ?? true} onChange={({ target }) => change(name, target.checked)} />
        ))}
      </div>
    </section>
  );
}
