import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { useChatPrefs } from "../../hooks/useChatPrefs.js";
import { useSay } from "../../hooks/useMessages.jsx";
import { MOST_LETTERS, REACTIONS } from "../../lib/chat.js";
import { setMuted } from "../../lib/chat-prefs.js";
import { onlyEmoji } from "../../lib/emoji.js";
import { badge, lastOnline } from "../../lib/format.js";
import { personName } from "../../lib/people.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { AttachIcon, BackIcon, ClockIcon, SendIcon, SmileIcon, Tick, Ticks } from "../Icons.jsx";
import { Menu } from "../Menu.jsx";
import { Sticker } from "../Sticker.jsx";
import { ChatInfo } from "./ChatInfo.jsx";
import { GroupPicture } from "./ChatList.jsx";
import { ChatSettings } from "./ChatSettings.jsx";
import { Picker } from "./Picker.jsx";

const time = (at) => new Date(at * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const dayOf = (at) => new Date(at * 1000).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
const still = async () => {};

/// A file in the chat. It can be taken while it waits in the inbox, as `share`.
function FileBubble({ file, share, actions }) {
  return (
    <>
      <div className="chat-file">
        <span className="badge" aria-hidden="true">{badge(file.name)}</span>
        <div><strong>{file.name}</strong><small>{formatBytes(file.size)}{share?.saved ? " · in your downloads" : ""}</small></div>
      </div>
      {share && !share.saved && (
        <div className="chat-file-buttons">
          <ActionButton className="save" action={() => actions.receive(share, still)}>Accept</ActionButton>
          <ActionButton className="ghost decline" action={() => actions.removeShare(share, still)}>Decline</ActionButton>
        </div>
      )}
    </>
  );
}

/// One of a few colours for a person's name in a group, always the same one.
const colour = (user) => parseInt(user.slice(0, 4), 16) % 6;

/// How far a message of one's own got.
function State({ state, seen }) {
  if (state) return <span role="img" aria-label="Sending"><ClockIcon /></span>;
  return seen ? <span role="img" className="seen" title="Seen" aria-label="Seen"><Ticks /></span> : <span role="img" title="Sent" aria-label="Sent"><Tick /></span>;
}

/// Who reacted with what, each emoji once. Pressing one adds or takes back one's own.
function Reactions({ reactions, who, me, disabled, onReact }) {
  const [react, busy] = useAction(onReact);
  const nameOf = (user) => (user === me ? "You" : who.group ? (who.members.has(user) ? personName(who.members.get(user)) : "Someone who left") : who.name);
  return (
    <div className="reactions">
      {[...new Set(reactions.map(({ emoji }) => emoji))].map((emoji) => {
        const users = reactions.filter((one) => one.emoji === emoji).map(({ sender }) => sender);
        const names = users.map(nameOf).join(", ");
        const mine = users.includes(me);
        return (
          <button key={emoji} type="button" aria-pressed={mine} title={names} aria-label={`${emoji} from ${names}`} disabled={busy || disabled} onClick={() => react(mine ? null : emoji)}>
            {emoji}{users.length > 1 && <span>{users.length}</span>}
          </button>
        );
      })}
    </div>
  );
}

/// Asks once more before a message is deleted.
const AskDelete = ({ message, onDelete, onClose }) => (
  <div className="message-ask" role="group" aria-label="Delete this message">
    {message.mine && !message.deleted && <ActionButton className="danger" action={() => onDelete(true)}>Delete for everyone</ActionButton>}
    <ActionButton className="ghost" action={async () => { await onDelete(false); onClose(); }}>Delete for me</ActionButton>
    <button type="button" className="ghost" onClick={onClose}>Keep</button>
  </div>
);

function Message({ message, before, who, me, chatKey, inbox, seen, actions, onEdit }) {
  const say = useSay();
  const [asking, setAsking] = useState(false);
  const { id, messageId, sender, mine, at, text, sticker, file, state, problem, deleted, edited, reactions = [] } = message;
  const day = dayOf(at);
  const newDay = !before || dayOf(before.at) !== day;
  const first = newDay || before.sender !== sender;
  const member = who.members.get(sender);
  const own = reactions.find((one) => one.sender === me)?.emoji;
  const react = (emoji) => actions.react(chatKey, message, emoji);
  const share = file && !mine ? inbox.find((one) => file.shares.includes(one.share_id)) : null;
  const readable = text || sticker || file;
  const items = [
    ...(readable && !who.blocked ? REACTIONS.map((emoji) => ({ label: emoji, name: `React with ${emoji}`, quick: true, pressed: own === emoji, action: () => react(own === emoji ? null : emoji) })) : []),
    ...(text ? [{ label: "Copy", action: async () => {
      await navigator.clipboard.writeText(text);
      say("The message was copied.", false, "passing");
    } }] : []),
    ...(share?.saved ? [{ label: "Save again", action: () => actions.receive(share, still) }] : []),
    ...(mine && text && who.canWrite ? [{ label: "Edit", action: () => onEdit(message) }] : []),
    { label: "Delete", danger: true, action: () => setAsking(true) },
  ];
  return (
    <>
      {newDay && <li className="chat-day"><span>{day}</span></li>}
      <li className={`message${mine ? " mine" : ""}${first ? " first" : ""}`}>
        <div className="message-line">
          <div className={`bubble${sticker ? " with-sticker" : text && onlyEmoji(text) ? " large" : ""}`}>
            {who.group && !mine && first && <span className={`message-from colour-${colour(sender)}`}>{member ? personName(member) : "Someone who left"}</span>}
            {deleted ? <em>{mine ? "You deleted this message." : "This message was deleted."}</em>
              : text ?? (sticker ? <Sticker id={sticker} /> : file ? <FileBubble file={file} share={share} actions={actions} />
                : <em>This message was written before this browser joined, so it cannot be read here.</em>)}
            {typeof sticker === "object" && !mine && <ActionButton className="link keep-sticker" action={async () => {
              await actions.addSticker(sticker);
              say("Added to your stickers.");
            }}>Keep sticker</ActionButton>}
            <span className="message-at">
              {edited && <span>edited</span>}
              <time dateTime={new Date(at * 1000).toISOString()}>{time(at)}</time>
              {mine && !deleted && state !== "failed" && <State state={state} seen={id <= seen} />}
            </span>
          </div>
          {/* The server has to have it first. */}
          {id && <Menu label="React, edit or delete" items={items} />}
        </div>
        {reactions.length > 0 && <Reactions reactions={reactions} who={who} me={me} disabled={who.blocked} onReact={react} />}
        {asking && <AskDelete message={message} onClose={() => setAsking(false)} onDelete={(everyone) => actions.deleteMessage(chatKey, message, everyone)} />}
        {state === "failed" && <p className="message-failed">Not sent. {problem} <button type="button" className="link" onClick={() => actions.sendMessage(chatKey, sticker ? { sticker } : { text }, messageId)}>Try again</button></p>}
      </li>
    </>
  );
}

/// Writes to the chat, or changes the message `editing`.
function Composer({ chatKey, name, file, setFile, editing, onEdited, actions }) {
  const { enter } = useChatPrefs();
  const field = useRef(null);
  const picker = useRef(null);
  const [empty, setEmpty] = useState(true);
  const [picking, setPicking] = useState(false);
  const [send, busy] = useAction(async () => {
    const text = field.current.value.trim();
    if (editing) {
      if (!text) return;
      if (text !== editing.text) await actions.editMessage(chatKey, editing, text);
      onEdited();
      return;
    }
    if (text) {
      // Not awaited: it is in the chat at once, and says there if it could not be sent.
      actions.sendMessage(chatKey, { text });
      field.current.value = "";
      field.current.style.height = "";
      setEmpty(true);
    }
    if (file) {
      await actions.send(file, chatKey);
      setFile(null);
      picker.current.value = "";
    }
    field.current.focus({ preventScroll: true });
  });
  const typed = () => {
    if (!field.current) return;
    setEmpty(!field.current.value.trim());
    field.current.style.height = "";
    field.current.style.height = `${Math.min(field.current.scrollHeight + 2, 140)}px`;
  };
  // What is edited takes the field's place, and what was being written comes back after.
  const draft = useRef("");
  useEffect(() => {
    if (!editing) return undefined;
    const box = field.current;
    draft.current = box.value;
    box.value = editing.text;
    typed();
    box.focus({ preventScroll: true });
    return () => {
      box.value = draft.current;
      typed();
    };
  }, [editing]);
  /// Put it where the cursor was. The field is not focused: a phone would open its keyboard.
  const write = (emoji) => {
    const { selectionStart: from, selectionEnd: to, value } = field.current;
    if (value.length - (to - from) + emoji.length > MOST_LETTERS) return;
    field.current.setRangeText(emoji, from, to, "end");
    typed();
  };
  return (
    <form className="composer" onSubmit={(event) => { event.preventDefault(); send(); }}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || (!picking && !editing)) return;
        if (picking) setPicking(false);
        else onEdited();
        field.current.focus({ preventScroll: true });
      }}>
      {picking && <Picker actions={actions} onEmoji={write} onSticker={(sticker) => { actions.sendMessage(chatKey, { sticker }); setPicking(false); }} />}
      {editing && (
        <div className="editing" id="chat-editing">
          <div><strong>Edit message</strong><span>{editing.text}</span></div>
          <button type="button" className="ghost" aria-label="Stop editing" disabled={busy} onClick={onEdited}>×</button>
        </div>
      )}
      {file && !editing && (
        <div className="picked" id="chat-picked">
          <span className="badge" aria-hidden="true">{badge(file.name, file.type)}</span>
          <div><strong>{file.name}</strong><span>{formatBytes(file.size)}</span></div>
          <button type="button" className="ghost" aria-label="Do not send this file" disabled={busy} onClick={() => { setFile(null); picker.current.value = ""; }}>×</button>
        </div>
      )}
      <button type="button" id="chat-pick" className="attach" title="Emoji and stickers" aria-label="Emoji and stickers" aria-expanded={picking} onClick={() => setPicking(!picking)}><SmileIcon /></button>
      <label className="attach" title="Attach a file" hidden={Boolean(editing)}>
        <AttachIcon />
        <input id="chat-file" ref={picker} type="file" aria-label="Attach a file" disabled={busy} onChange={(event) => setFile(event.target.files[0] ?? null)} />
      </label>
      <textarea id="chat-text" ref={field} rows={1} maxLength={MOST_LETTERS} placeholder={`Message ${name}`} aria-label={`Message ${name}`} onInput={typed}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
          if (enter ? event.shiftKey : !(event.ctrlKey || event.metaKey)) return;
          event.preventDefault();
          send();
        }} />
      <button id="chat-send" type="submit" aria-label={editing ? "Save" : "Send"} disabled={busy || (empty && (editing || !file))}><SendIcon /></button>
    </form>
  );
}

/// The open chat. `active` while its screen is the one shown.
export function Chat({ view, chat: { key, messages: stored, extra, more }, direct, who, active, actions, onClose }) {
  const { inbox, chats } = view;
  // Friends who are connected directly both have the chat open, even without internet.
  const online = !who.group && (direct || Boolean(chats[key]?.online));
  const last = chats[key]?.lastOnline;
  // What stands in for the messages: "info", "settings" or nothing.
  const [about, setAbout] = useState(null);
  const [editing, setEditing] = useState(null);
  const stopEditing = useCallback(() => setEditing(null), []);
  const [clearing, setClearing] = useState(false);
  const { look, size, muted } = useChatPrefs();
  const isMuted = muted.includes(key);
  const block = (on) => actions.setBlocked({ user_id: key, username: who.name }, on);
  const list = useRef(null);
  const [file, setFile] = useState(null);
  // What the server does not have yet follows what it has. Without internet there is only that.
  const messages = useMemo(() => (stored || extra.length > 0 ? [...(stored ?? []), ...extra] : null), [stored, extra]);
  const newest = stored?.at(-1)?.id;
  const height = useRef(0);
  const oldest = useRef(null);
  const atEnd = useRef(true);
  const resizes = useRef(null);
  const before = useRef([]);
  // Follow new messages, but stay in place when earlier ones are added above, or one
  // further up is changed.
  useLayoutEffect(() => {
    const box = list.current;
    const earlier = oldest.current !== null && stored?.[0]?.id < oldest.current;
    const now = [messages?.at(-1)?.messageId, active, about];
    const same = messages !== null && now.every((one, index) => one === before.current[index]);
    before.current = now;
    if (earlier) box.scrollTop += box.scrollHeight - height.current;
    else if (!same || atEnd.current) box.scrollTop = box.scrollHeight;
    height.current = box.scrollHeight;
    oldest.current = stored?.[0]?.id ?? null;
  }, [stored, messages, active, about]);
  // The newest message stays in view when the list gets smaller, as by the picker or a
  // phone's keyboard.
  useEffect(() => {
    const box = list.current;
    // Only going up leaves the end. The list can also change its size before it hears of
    // having been scrolled there.
    let [top, tall, high] = [box.scrollTop, box.scrollHeight, box.clientHeight];
    const moved = () => {
      const near = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
      // A picture that takes its real size moves the list too.
      const resized = box.scrollHeight !== tall || box.clientHeight !== high;
      atEnd.current = near || (atEnd.current && (resized || box.scrollTop >= top));
      [top, tall, high] = [box.scrollTop, box.scrollHeight, box.clientHeight];
    };
    const sizes = new ResizeObserver(() => { if (atEnd.current) box.scrollTop = box.scrollHeight; });
    box.addEventListener("scroll", moved, { passive: true });
    sizes.observe(box);
    resizes.current = sizes;
    return () => {
      box.removeEventListener("scroll", moved);
      sizes.disconnect();
    };
  }, []);
  // A picture at the end takes its size after it was drawn.
  useEffect(() => {
    const last = list.current.lastElementChild;
    if (!last) return undefined;
    resizes.current.observe(last);
    return () => resizes.current.unobserve(last);
  }, [messages]);
  // Seen, once it is on the screen.
  useEffect(() => {
    if (!active) return undefined;
    const seen = () => { if (!document.hidden) actions.readChat(key, newest); };
    seen();
    document.addEventListener("visibilitychange", seen);
    return () => {
      document.removeEventListener("visibilitychange", seen);
      actions.readChat(null);
    };
  }, [active, key, newest, actions]);
  const drop = (event) => {
    event.preventDefault();
    const [dropped] = event.dataTransfer?.files ?? [];
    if (dropped) setFile(dropped);
  };
  return (
    <section className="panel chat" id="chat" aria-label={`Chat with ${who.name}`} onDragOver={(event) => event.preventDefault()} onDrop={drop}>
      <header className="chat-head">
        <button type="button" id="chat-close" className="icon" aria-label="Close the chat" onClick={onClose}><BackIcon /></button>
        {who.group ? <GroupPicture /> : <Avatar number={who.avatar} name={who.name} />}
        <div><h2><button type="button" id="chat-info" title={who.group ? "Group info" : "Friend info"} onClick={() => setAbout("info")}>{who.name}</button></h2><p className={`meta${online ? " online" : ""}`} id="chat-state" data-direct={direct}>{who.group ? who.about : online ? "Online" : last ? `Last online ${lastOnline(new Date(last * 1000))}` : ""}</p></div>
        <Menu label="More for this chat" items={[
          { label: who.group ? "Group info" : "Friend info", action: () => setAbout("info") },
          { label: "Chat settings", action: () => setAbout("settings") },
          { label: isMuted ? "Unmute this chat" : "Mute this chat", action: () => setMuted(key, !isMuted) },
          ...(who.group ? [] : [{ label: who.blocked ? "Unblock" : "Block", danger: !who.blocked, action: () => block(!who.blocked) }]),
          { label: "Clear this chat", danger: true, action: () => setClearing(true) },
        ]} />
      </header>
      <ol id="messages" ref={list} className="messages" data-look={look} data-size={size} role="log" tabIndex={0} aria-label="Messages">
        {more && <li className="chat-day"><ActionButton id="earlier" className="ghost" action={() => actions.earlierMessages(key)}>Show earlier messages</ActionButton></li>}
        {messages === null ? <li className="chat-empty">Opening…</li>
          : messages.length === 0 && <li className="chat-empty">Say hello, or send a file with the clip below. Only the people in this chat can read it.</li>}
        {messages?.map((message, index) => (
          <Message key={message.messageId} message={message} before={messages[index - 1]} who={who} me={view.id?.user} onEdit={setEditing} chatKey={key} inbox={inbox} seen={chats[key]?.seen ?? 0} actions={actions} />
        ))}
      </ol>
      {clearing && (
        <div className="clear-ask" role="group" aria-label="Clear this chat">
          <p>Clear this chat for you? {who.group ? "The others keep" : `${who.name} keeps`} it. This cannot be undone.</p>
          <ActionButton className="danger" action={async () => { await actions.clearChat(key); setClearing(false); }}>Clear</ActionButton>
          <button type="button" className="ghost" onClick={() => setClearing(false)}>Keep</button>
        </div>
      )}
      {who.canWrite ? <Composer key={key} chatKey={key} name={who.name} file={file} setFile={setFile} editing={editing} onEdited={stopEditing} actions={actions} />
        : who.blocked ? (
          <div className="composer-off" id="chat-blocked">
            <p>You blocked {who.name}. Neither of you can send the other messages or files, or see the other nearby or online.</p>
            <ActionButton className="ghost" action={() => block(false)}>Unblock</ActionButton>
          </div>
        ) : <p className="composer-off">Only the admin can send messages in this group.</p>}
      {about === "settings" && <ChatSettings shown={view.shown} blocked={view.blocked} actions={actions} onClose={() => setAbout(null)} />}
      {about === "info" && <ChatInfo chatKey={key} who={who} view={view} actions={actions} onClose={() => setAbout(null)} />}
    </section>
  );
}
