import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { BellIcon } from "./Icons.jsx";
import { FileCard, NoteCard } from "./NoteCard.jsx";

const NOTHING = { card: null, history: [] };
const silent = { subscribe: () => () => {}, getState: () => NOTHING };
/// How many cards the pile has. The rest are listed when it is spread out.
const PILE = 3;
/// The bell in the top bar and the panel it opens: a pile of cards with what happened, kept
/// until it is cleared, and a file on its way in front. The bell's ring fills as it moves.
/// `onOpen(note)` goes to what a card is about.
export function Notifications({ messages: { notes, unread, read, seen, clear }, transfers = silent, onOpen }) {
  const { card } = useSyncExternalStore(transfers.subscribe, transfers.getState, () => NOTHING);
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const root = useRef(null);
  const button = useRef(null);
  useEffect(() => { if (open && unread > 0) read(); }, [open, unread, read]);
  useEffect(() => (open ? seen : undefined), [open, seen]);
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
  const listed = all ? notes : notes.slice(0, PILE - (running ? 1 : 0));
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
          <ul className={all ? "note-list" : "note-pile"} id="notification-list">
            {running && <FileCard card={card} onToggle={transfers.togglePause} />}
            {listed.map((note) => (
              <NoteCard key={note.id} as="li" note={note} onOpen={onOpen && ((one) => { setOpen(false); onOpen(one); })} />
            ))}
          </ul>
          {(more > 0 || all) && <button type="button" id="more-notifications" className="ghost" onClick={() => setAll(!all)}>{all ? "Show less" : `Show ${more} more`}</button>}
          {notes.length === 0 && !running && <p className="empty">Nothing new.</p>}
        </section>
      )}
    </div>
  );
}
