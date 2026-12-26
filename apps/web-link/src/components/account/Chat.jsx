import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { MOST_LETTERS } from "../../lib/chat.js";
import { badge } from "../../lib/format.js";
import { personName } from "../../lib/people.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { AttachIcon, SendIcon } from "../Icons.jsx";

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

function Message({ message, before, who, inbox, actions }) {
  const { sender, mine, at, text, file } = message;
  const day = dayOf(at);
  const newDay = !before || dayOf(before.at) !== day;
  const first = newDay || before.sender !== sender;
  const member = who.members.get(sender);
  return (
    <>
      {newDay && <li className="chat-day"><span>{day}</span></li>}
      <li className={`message${mine ? " mine" : ""}${first ? " first" : ""}`}>
        {who.group && !mine && first && <span className="message-from">{member ? personName(member) : "Someone who left"}</span>}
        <div className="bubble">
          {text ?? (file ? <FileBubble file={file} mine={mine} inbox={inbox} actions={actions} />
            : <em>This message was written before this browser joined, so it cannot be read here.</em>)}
        </div>
        <time dateTime={new Date(at * 1000).toISOString()}>{time(at)}</time>
      </li>
    </>
  );
}

function Composer({ chatKey, name, file, setFile, actions }) {
  const field = useRef(null);
  const picker = useRef(null);
  const [empty, setEmpty] = useState(true);
  const [send, busy] = useAction(async () => {
    const text = field.current.value.trim();
    if (file) {
      await actions.send(file, chatKey);
      setFile(null);
      picker.current.value = "";
    }
    if (text) {
      await actions.sendMessage(chatKey, text);
      field.current.value = "";
      field.current.style.height = "";
      setEmpty(true);
    }
    field.current.focus({ preventScroll: true });
  });
  const typed = () => {
    setEmpty(!field.current.value.trim());
    field.current.style.height = "";
    field.current.style.height = `${Math.min(field.current.scrollHeight + 2, 140)}px`;
  };
  return (
    <form className="composer" onSubmit={(event) => { event.preventDefault(); send(); }}>
      {file && (
        <div className="picked" id="chat-picked">
          <span className="badge" aria-hidden="true">{badge(file.name, file.type)}</span>
          <div><strong>{file.name}</strong><span>{formatBytes(file.size)}</span></div>
          <button type="button" className="ghost" aria-label="Do not send this file" disabled={busy} onClick={() => { setFile(null); picker.current.value = ""; }}>×</button>
        </div>
      )}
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
export function Chat({ chat: { key, messages: stored, extra, more }, direct, who, inbox, active, actions, onClose }) {
  const list = useRef(null);
  const [file, setFile] = useState(null);
  // What only came directly so far follows what the server has.
  const messages = useMemo(() => stored && [...stored, ...extra], [stored, extra]);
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
  }, [stored, messages, active]);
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
        <button type="button" id="chat-close" className="ghost icon" aria-label="Close the chat" onClick={onClose}>←</button>
        <Avatar number={who.avatar} name={who.name} />
        <div><h2>{who.name}</h2><p className={`meta${direct ? " direct" : ""}`} id="chat-way">{who.group ? who.about : direct ? "Connected directly, also works without internet" : "Over the internet"}</p></div>
      </header>
      <ol id="messages" ref={list} className="messages" role="log" tabIndex={0} aria-label="Messages">
        {more && <li className="chat-day"><ActionButton id="earlier" className="ghost" action={() => actions.earlierMessages(key)}>Show earlier messages</ActionButton></li>}
        {messages === null ? <li className="chat-empty">Opening…</li>
          : messages.length === 0 && <li className="chat-empty">Say hello, or send a file with the clip below. Only the people in this chat can read it.</li>}
        {messages?.map((message, index) => (
          <Message key={message.messageId} message={message} before={messages[index - 1]} who={who} inbox={inbox} actions={actions} />
        ))}
      </ol>
      <Composer key={key} chatKey={key} name={who.name} file={file} setFile={setFile} actions={actions} />
    </section>
  );
}
