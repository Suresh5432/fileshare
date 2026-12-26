import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { MOST_LETTERS } from "../../lib/chat.js";
import { onlyEmoji } from "../../lib/emoji.js";
import { badge, lastOnline } from "../../lib/format.js";
import { personName } from "../../lib/people.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { AttachIcon, BackIcon, ClockIcon, SendIcon, SmileIcon, Tick, Ticks } from "../Icons.jsx";
import { Sticker } from "../Sticker.jsx";
import { ChatInfo } from "./ChatInfo.jsx";
import { GroupPicture } from "./ChatList.jsx";
import { Picker } from "./Picker.jsx";

const time = (at) => new Date(at * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
const dayOf = (at) => new Date(at * 1000).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
const still = async () => {};

/// A file in the chat. It can be taken while it waits in the inbox.
function FileBubble({ file, mine, inbox, actions }) {
  const share = mine ? null : inbox.find((one) => file.shares.includes(one.share_id));
  return (
    <>
      <div className="chat-file">
        <span className="badge" aria-hidden="true">{badge(file.name)}</span>
        <div><strong>{file.name}</strong><small>{formatBytes(file.size)}{share?.saved ? " · in your downloads" : ""}</small></div>
      </div>
      {share && (
        <div className="chat-file-buttons">
          <ActionButton className="save" action={() => actions.receive(share, still)}>{share.saved ? "Save again" : "Accept"}</ActionButton>
          {!share.saved && <ActionButton className="ghost decline" action={() => actions.removeShare(share, still)}>Decline</ActionButton>}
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

function Message({ message, before, who, chatKey, inbox, seen, actions }) {
  const { messageId, sender, mine, at, text, sticker, file, state, problem } = message;
  const day = dayOf(at);
  const newDay = !before || dayOf(before.at) !== day;
  const first = newDay || before.sender !== sender;
  const member = who.members.get(sender);
  return (
    <>
      {newDay && <li className="chat-day"><span>{day}</span></li>}
      <li className={`message${mine ? " mine" : ""}${first ? " first" : ""}`}>
        <div className={`bubble${sticker ? " with-sticker" : text && onlyEmoji(text) ? " large" : ""}`}>
          {who.group && !mine && first && <span className={`message-from colour-${colour(sender)}`}>{member ? personName(member) : "Someone who left"}</span>}
          {text ?? (sticker ? <Sticker id={sticker} /> : file ? <FileBubble file={file} mine={mine} inbox={inbox} actions={actions} />
            : <em>This message was written before this browser joined, so it cannot be read here.</em>)}
          <span className="message-at">
            <time dateTime={new Date(at * 1000).toISOString()}>{time(at)}</time>
            {mine && state !== "failed" && <State state={state} seen={message.id <= seen} />}
          </span>
        </div>
        {state === "failed" && <p className="message-failed">Not sent. {problem} <button type="button" className="link" onClick={() => actions.sendMessage(chatKey, sticker ? { sticker } : { text }, messageId)}>Try again</button></p>}
      </li>
    </>
  );
}

function Composer({ chatKey, name, file, setFile, actions }) {
  const field = useRef(null);
  const picker = useRef(null);
  const [empty, setEmpty] = useState(true);
  const [picking, setPicking] = useState(false);
  const [send, busy] = useAction(async () => {
    const text = field.current.value.trim();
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
    setEmpty(!field.current.value.trim());
    field.current.style.height = "";
    field.current.style.height = `${Math.min(field.current.scrollHeight + 2, 140)}px`;
  };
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
        if (event.key !== "Escape" || !picking) return;
        setPicking(false);
        field.current.focus({ preventScroll: true });
      }}>
      {picking && <Picker onEmoji={write} onSticker={(sticker) => { actions.sendMessage(chatKey, { sticker }); setPicking(false); }} />}
      {file && (
        <div className="picked" id="chat-picked">
          <span className="badge" aria-hidden="true">{badge(file.name, file.type)}</span>
          <div><strong>{file.name}</strong><span>{formatBytes(file.size)}</span></div>
          <button type="button" className="ghost" aria-label="Do not send this file" disabled={busy} onClick={() => { setFile(null); picker.current.value = ""; }}>×</button>
        </div>
      )}
      <button type="button" id="chat-pick" className="attach" title="Emoji and stickers" aria-label="Emoji and stickers" aria-expanded={picking} onClick={() => setPicking(!picking)}><SmileIcon /></button>
      <label className="attach" title="Attach a file">
        <AttachIcon />
        <input id="chat-file" ref={picker} type="file" aria-label="Attach a file" disabled={busy} onChange={(event) => setFile(event.target.files[0] ?? null)} />
      </label>
      <textarea id="chat-text" ref={field} rows={1} maxLength={MOST_LETTERS} placeholder={`Message ${name}`} aria-label={`Message ${name}`} onInput={typed}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
          event.preventDefault();
          send();
        }} />
      <button id="chat-send" type="submit" aria-label="Send" disabled={busy || (empty && !file)}><SendIcon /></button>
    </form>
  );
}

/// The open chat. `active` while its screen is the one shown.
export function Chat({ view, chat: { key, messages: stored, extra, more }, direct, who, active, actions, onClose }) {
  const { inbox, chats } = view;
  // Friends who are connected directly both have the chat open, even without internet.
  const online = !who.group && (direct || Boolean(chats[key]?.online));
  const last = chats[key]?.lastOnline;
  const [about, setAbout] = useState(false);
  const list = useRef(null);
  const [file, setFile] = useState(null);
  // What the server does not have yet follows what it has. Without internet there is only that.
  const messages = useMemo(() => (stored || extra.length > 0 ? [...(stored ?? []), ...extra] : null), [stored, extra]);
  const newest = stored?.at(-1)?.id;
  const height = useRef(0);
  const oldest = useRef(null);
  // Follow new messages, but stay in place when earlier ones are added above.
  useLayoutEffect(() => {
    const box = list.current;
    const earlier = oldest.current !== null && stored?.[0]?.id < oldest.current;
    box.scrollTop = earlier ? box.scrollTop + box.scrollHeight - height.current : box.scrollHeight;
    height.current = box.scrollHeight;
    oldest.current = stored?.[0]?.id ?? null;
  }, [stored, messages, active, about]);
  // The newest message stays in view when the list gets smaller, as by the picker or a
  // phone's keyboard.
  useEffect(() => {
    const box = list.current;
    let atEnd = true;
    const moved = () => { atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 40; };
    const sizes = new ResizeObserver(() => { if (atEnd) box.scrollTop = box.scrollHeight; });
    box.addEventListener("scroll", moved, { passive: true });
    sizes.observe(box);
    return () => {
      box.removeEventListener("scroll", moved);
      sizes.disconnect();
    };
  }, []);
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
        <div><h2><button type="button" id="chat-info" title={who.group ? "Group info" : "Friend info"} onClick={() => setAbout(true)}>{who.name}</button></h2><p className={`meta${online ? " online" : ""}`} id="chat-state" data-direct={direct}>{who.group ? who.about : online ? "Online" : last ? `Last online ${lastOnline(new Date(last * 1000))}` : ""}</p></div>
      </header>
      <ol id="messages" ref={list} className="messages" role="log" tabIndex={0} aria-label="Messages">
        {more && <li className="chat-day"><ActionButton id="earlier" className="ghost" action={() => actions.earlierMessages(key)}>Show earlier messages</ActionButton></li>}
        {messages === null ? <li className="chat-empty">Opening…</li>
          : messages.length === 0 && <li className="chat-empty">Say hello, or send a file with the clip below. Only the people in this chat can read it.</li>}
        {messages?.map((message, index) => (
          <Message key={message.messageId} message={message} before={messages[index - 1]} who={who} chatKey={key} inbox={inbox} seen={chats[key]?.seen ?? 0} actions={actions} />
        ))}
      </ol>
      <Composer key={key} chatKey={key} name={who.name} file={file} setFile={setFile} actions={actions} />
      {about && <ChatInfo chatKey={key} who={who} view={view} actions={actions} onClose={() => setAbout(false)} />}
    </section>
  );
}
