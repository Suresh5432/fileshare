import { useState } from "react";
import { ActionButton } from "../components/ActionButton.jsx";
import { Avatar } from "../components/Avatar.jsx";
import { HoldButton } from "../components/HoldButton.jsx";
import { ReceiveIcon, SendIcon } from "../components/Icons.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { SayProvider, useMessages, useSay } from "../hooks/useMessages.jsx";
import { useAction } from "../hooks/useAction.js";
import { useProfile } from "../hooks/useProfile.js";
import { AVATARS } from "../lib/avatars.js";
import { duration, speed } from "../lib/profile.js";
import { formatBytes } from "../lib/sharely-link-core.js";

const date = (seconds, options) => new Date(seconds * 1000).toLocaleString(undefined, options);
const LONG = { day: "numeric", month: "long", year: "numeric" };
const SHORT = { day: "numeric", month: "short", year: "numeric", hour: "numeric", minute: "2-digit" };

function Pictures({ mine, actions }) {
  const [choose, busy] = useAction((number) => actions.choose(mine, number));
  return (
    <div id="pictures">
      <div className="picture-grid" role="group" aria-label="Pictures">
        {AVATARS.map(({ label }, number) => (
          <button key={label} type="button" aria-label={label} aria-pressed={mine.avatar === number} disabled={busy} onClick={() => choose(number)}>
            <Avatar number={number} />
          </button>
        ))}
      </div>
      <p className="note">Your friends, your groups and people near you on the Nearby page see your picture.</p>
      {mine.avatar !== null && <ActionButton id="no-picture" className="ghost" action={() => actions.choose(mine, null)}>Remove my picture</ActionButton>}
    </div>
  );
}

function About({ mine, actions }) {
  const [choosing, setChoosing] = useState(false);
  const { username, contact, avatar, created_at: created } = mine;
  return (
    <section className="panel" id="about">
      <div className="profile-head">
        <Avatar className="large" number={avatar} name={username} label={AVATARS[avatar] ? `Your picture: ${AVATARS[avatar].label}` : "You have no picture yet"} />
        <div>
          <h2 id="profile-name">{username ?? "Your account"}</h2>
          {contact && <p className="meta" id="profile-email">{contact}</p>}
          <p className="meta" id="profile-since">Member since {date(created, LONG)}</p>
        </div>
        <button type="button" id="change-picture" className={choosing ? "ghost" : ""} aria-expanded={choosing} onClick={() => setChoosing(!choosing)}>
          {choosing ? "Done" : avatar === null ? "Choose a picture" : "Change picture"}
        </button>
      </div>
      {choosing && <Pictures mine={mine} actions={actions} />}
    </section>
  );
}

function Totals({ id, title, Icon, totals: { files, size_bytes: size, duration_ms: time } }) {
  const facts = [
    ["Data", formatBytes(size)],
    ["Total time", duration(time)],
    ["Average time per file", files > 0 ? duration(Math.round(time / files)) : "–"],
    ["Average speed", speed(size, time)],
  ];
  return (
    <section className="panel half totals" id={id}>
      <h2><Icon />{title}</h2>
      <p className="total"><strong>{files.toLocaleString()}</strong> {files === 1 ? "file" : "files"}</p>
      <dl>{facts.map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
    </section>
  );
}

const FILTERS = { all: "All", sent: "Sent", received: "Received" };

function History({ history: list, filter, actions }) {
  const say = useSay();
  const [show] = useAction(actions.load);
  const { transfers, more } = list;
  return (
    <section className="panel" id="profile-history">
      <div className="panel-head">
        <div>
          <h2>History</h2>
          <p className="meta">Your newest 500 transfers, from every browser you sign in to. File names are never kept.</p>
        </div>
        <Segmented label="Show" choices={FILTERS} value={filter} onChoose={show} />
      </div>
      {transfers.length === 0 && <p className="empty">Nothing here yet. Files you send or receive from now on are counted.</p>}
      <ul className="list">
        {transfers.map(({ id, direction, size_bytes: size, duration_ms: time, finished_at: at }) => (
          <li key={id} className={direction}>
            <span className="words"><strong>{FILTERS[direction]} · {formatBytes(size)}</strong><small>{date(at, SHORT)}</small></span>
            <span className="took">{duration(time)}<small>{speed(size, time)}</small></span>
          </li>
        ))}
      </ul>
      <div className="history-buttons">
        {more && <ActionButton id="more-history" className="ghost" action={() => actions.more(list, filter)}>Show more</ActionButton>}
        {transfers.length > 0 && (
          <HoldButton id="clear-history" className="ghost" action={actions.clear}
            onArm={() => say("Press again to clear your history and totals. This cannot be undone.")}>Clear history</HoldButton>
        )}
      </div>
    </section>
  );
}

export default function Profile() {
  const messages = useMessages();
  const { view: { signedIn, mine, history, filter }, actions } = useProfile(messages.say);
  return (
    <SayProvider say={messages.say}>
      <header className="topbar">
        <a className="brand" href="/">Sharely</a>
        <h1>Profile</h1>
        <div className="nav-actions"><ThemeToggle /></div>
      </header>
      <main id="app">
        <Toasts messages={messages} />
        <div id="profile">
          <p><a href="/l/dashboard">← Your account</a></p>
          {signedIn === undefined && <p className="note">Opening…</p>}
          {signedIn === false && <section className="panel"><h2>You are not signed in</h2><p><a href="/l/dashboard">Sign in</a> to see your profile.</p></section>}
          {signedIn && (
            <div className="views">
              <About mine={mine} actions={actions} />
              <Totals id="total-sent" title="Sent" Icon={SendIcon} totals={mine.sent} />
              <Totals id="total-received" title="Received" Icon={ReceiveIcon} totals={mine.received} />
              <History history={history} filter={filter} actions={actions} />
              <p className="note">Counting began when this page was added. Links that others download, and files moved in the apps, are not counted here.</p>
            </div>
          )}
        </div>
      </main>
    </SayProvider>
  );
}
