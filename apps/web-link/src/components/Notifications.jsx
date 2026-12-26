import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { badge } from "../lib/format.js";
import { formatBytes } from "../lib/sharely-link-core.js";
import { useAction } from "../hooks/useAction.js";
import { canNotify, notifies, setNotifies } from "../lib/notify.js";
import { BellIcon } from "./Icons.jsx";
import { Toggle } from "./Toggle.jsx";

const NOTHING = { card: null, history: [] };
const silent = { subscribe: () => () => {}, getState: () => NOTHING };
/// How many are listed before the rest are stacked behind them.
const SPREAD = 4;
const RESULTS = { done: "Complete", failed: "Failed", cancelled: "Cancelled" };
const time = (at) => at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });

function Files({ card, history, transfers }) {
  const running = card && !card.result;
  if (!running && history.length === 0) return null;
  return (
    <>
      <h3>Files</h3>
      <ul className="notes" id="notification-files">
        {running && (
          <li className="note-card moving">
            <span className="badge" aria-hidden="true">{badge(card.name)}</span>
            <div>
              <strong>{card.name}</strong>
              <progress max={100} value={card.percent} aria-label={card.name} />
              <small>{card.paused ? "Paused" : card.detail}</small>
            </div>
            <button type="button" className="ghost" onClick={transfers.togglePause}>{card.paused ? "Resume" : "Pause"}</button>
          </li>
        )}
        {history.slice(0, 5).map(({ id, name, size, direction, result, at }) => (
          <li key={id} className={`note-card ${result}`}>
            <span className="badge" aria-hidden="true">{badge(name)}</span>
            <div><strong>{name}</strong><small>{direction === "sent" ? "Sent" : "Received"} · {formatBytes(size)} · {RESULTS[result]}</small></div>
            <time>{time(at)}</time>
          </li>
        ))}
      </ul>
    </>
  );
}

/// The switch for the system's own notifications.
function OnSystem() {
  const [on, setOn] = useState(notifies);
  const [change] = useAction(async (wanted) => {
    await setNotifies(wanted);
    setOn(notifies());
  });
  if (!canNotify()) return null;
  return (
    <div className="form"><Toggle id="system-notifications" label="Show them outside the browser too" checked={on} onChange={({ target }) => change(target.checked)}
      note="As your computer or phone shows them, while Sharely is open in the background" /></div>
  );
}

/// The bell in the top bar and the panel it opens: files on their way, then what happened
/// while this page was open. The bell's ring fills as a file moves.
export function Notifications({ messages: { notes, unread, read, clear }, transfers = silent }) {
  const { card, history } = useSyncExternalStore(transfers.subscribe, transfers.getState, () => NOTHING);
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const root = useRef(null);
  const button = useRef(null);
  useEffect(() => { if (open && unread > 0) read(); }, [open, unread, read]);
  useEffect(() => {
    if (!open) return undefined;
    const outside = (event) => { if (!root.current.contains(event.target)) setOpen(false); };
    const key = (event) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      button.current.focus();
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", key);
    };
  }, [open]);
  const running = card && !card.result;
  const listed = all ? notes : notes.slice(0, SPREAD);
  const more = notes.length - listed.length;
  return (
    <div className="notifications" ref={root}>
      <button ref={button} type="button" id="notifications-button" className="icon-button bell" aria-expanded={open} aria-controls="notifications"
        aria-label={unread > 0 ? `Notifications, ${unread} new` : "Notifications"} title="Notifications" onClick={() => { setOpen(!open); setAll(false); }}>
        {running && <svg className="ring" viewBox="0 0 44 44" aria-hidden="true"><circle cx="22" cy="22" r="20" pathLength="100" strokeDasharray={`${card.percent} 100`} /></svg>}
        <BellIcon />
        {unread > 0 && <span className="count">{unread > 99 ? "99+" : unread}</span>}
      </button>
      {open && (
        <section id="notifications" className="notification-panel" aria-label="Notifications">
          <header>
            <h2>Notifications</h2>
            {notes.length > 0 && <button type="button" id="clear-notifications" className="ghost" onClick={clear}>Clear</button>}
          </header>
          <OnSystem />
          <Files card={card} history={history} transfers={transfers} />
          {notes.length > 0 && <h3>Earlier</h3>}
          <ul className="notes" id="notification-list">
            {listed.map(({ id, text, error, at }) => (
              <li key={id} className={`note-card${error ? " failed" : ""}`}><div>{text}</div><time>{time(at)}</time></li>
            ))}
          </ul>
          {more > 0 && <button type="button" id="more-notifications" className="note-stack" onClick={() => setAll(true)}>Show {more} more</button>}
          {notes.length === 0 && history.length === 0 && !running && <p className="empty">Nothing new.</p>}
        </section>
      )}
    </div>
  );
}
