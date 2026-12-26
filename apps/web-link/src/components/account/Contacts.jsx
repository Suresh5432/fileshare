import { useRef, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { contactKey } from "../../lib/account.js";
import { personName } from "../../lib/people.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";
import { Form } from "../Form.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { Heart } from "../Heart.jsx";
import { Menu } from "../Menu.jsx";
import { Grip, Row, Rows } from "../Rows.jsx";
import { ChatButton } from "./ChatButton.jsx";
import { Search } from "../Search.jsx";

function Contact({ contact, avatar, chat, isOpen, index, count, sorted, actions, onSendTo }) {
  const say = useSay();
  const { name } = contact;
  const key = contactKey(contact);
  return (
    <Row data-contact={key} picture={<Avatar number={avatar} name={name} />} text={<strong>{name}</strong>} grip={sorted && <Grip name={name} />}>
      {(fold) => (
        <>
          {chat && <ChatButton id={key} name={name} chat={chat} isOpen={isOpen} actions={actions} />}
          {!chat && <button type="button" className="send-contact" onClick={() => onSendTo(key)}>Send</button>}
          <HoldButton className="ghost remove" aria-label={`Remove ${name}`} action={() => actions.removeContact(contact, fold)}
            onArm={() => say(`Press again to remove ${name}. You will not be able to send each other files until one of you adds the other again.`, false, "passing")}>Remove</HoldButton>
          <Heart on={Boolean(contact.favourite)} label={`${name} is a favourite`} onToggle={() => actions.favourContact(contact, !contact.favourite)} />
          <Menu label={`More for ${name}`} items={[
            ...(chat ? [{ label: "Send a file", action: () => onSendTo(key) }] : []),
            { label: contact.user ? "Copy account ID" : "Copy device key", action: async () => {
              await navigator.clipboard.writeText(key);
              say(`${name}'s code was copied.`);
            } },
            { label: "Move up", disabled: !sorted || index === 0, action: () => actions.moveContact(index, index - 1) },
            { label: "Move down", disabled: !sorted || index === count - 1, action: () => actions.moveContact(index, index + 1) },
          ]} />
        </>
      )}
    </Row>
  );
}

/// People who have not both agreed yet.
const Requests = ({ people, actions }) => (
  <Rows id="requests" still>
    {people.filter(({ state }) => state !== "friend").map((person) => (
      <Row key={person.user_id} data-person={personName(person)} picture={<Avatar number={person.avatar} name={personName(person)} />} text={
        <><strong>{personName(person)}</strong><small>{person.state === "asks" ? "wants to be your friend" : "has not accepted yet"}</small></>}>
        {(fold) => (
          <>
            {person.state === "asks" && <ActionButton className="accept" action={() => actions.acceptPerson(person)}>Accept</ActionButton>}
            <ActionButton className="ghost decline" action={() => actions.dropPerson(person, fold)}>{person.state === "asks" ? "Decline" : "Cancel"}</ActionButton>
          </>
        )}
      </Row>
    ))}
  </Rows>
);

export function Contacts({ contacts, people, chats, open, actions, onSendTo }) {
  const [wanted, setWanted] = useState("");
  const sought = wanted.trim().toLowerCase();
  const found = contacts.filter((contact) => contact.name.toLowerCase().includes(sought));
  const person = useRef(null);
  const ask = async () => {
    await actions.askPerson(person.current.value);
    person.current.value = "";
  };
  const name = useRef(null);
  const code = useRef(null);
  const add = async () => {
    await actions.addContact(name.current.value, code.current.value);
    name.current.value = "";
    code.current.value = "";
  };
  return (
    <section className="panel half" id="people">
      <div className="panel-head">
        <h2>Friends</h2>
        <Search label="Search friends" hidden={contacts.length === 0} onSearch={setWanted} />
      </div>
      <p id="contacts-empty" className="meta" hidden={contacts.length > 0}>Add a friend once, then chat and send each other files whenever you like.</p>
      <Form id="ask-form" buttonId="ask" button="Add friend" action={ask}>
        <label htmlFor="person">Add a friend</label>
        <input id="person" ref={person} autoComplete="off" autoCapitalize="none" spellCheck={false} placeholder="Their username or email address" />
        <p className="note">They get a request. Once they accept, you can chat and send files.</p>
      </Form>
      <Requests people={people} actions={actions} />
      <Rows id="contacts" still onMove={actions.moveContact} data-empty={contacts.length > 0 ? "Nobody by that name." : undefined}>
        {found.map((contact, index) => (
          <Contact key={contactKey(contact)} contact={contact} avatar={people.find((one) => one.user_id === contact.user)?.avatar} chat={people.some((one) => one.user_id === contact.user && one.state === "friend") && (chats[contact.user] ?? { unread: 0 })} isOpen={open === contact.user} index={index} count={found.length} sorted={!sought}
            actions={actions} onSendTo={onSendTo} />
        ))}
      </Rows>
      <details>
      <summary>Add by account ID instead</summary>
      <div className="form">
        <label htmlFor="contact-name">Name</label>
        <input id="contact-name" ref={name} autoComplete="off" maxLength={128} />
        <label htmlFor="contact-code">Account ID or device key</label>
        <input id="contact-code" ref={code} autoComplete="off" spellCheck={false} />
        <ActionButton id="add-contact" action={add}>Add contact</ActionButton>
        <p className="note">Get the code from the person directly: whoever it belongs to is who you will be exchanging files with. They need to add yours too.</p>
      </div>
      </details>
    </section>
  );
}
