import { useRef, useState } from "react";
import { useSay } from "../../hooks/useMessages.jsx";
import { contactKey } from "../../lib/account.js";
import { personName } from "../../lib/people.js";
import { ActionButton } from "../ActionButton.jsx";
import { Form } from "../Form.jsx";
import { Heart } from "../Heart.jsx";
import { Menu } from "../Menu.jsx";
import { Grip, Row, Rows } from "../Rows.jsx";
import { Search } from "../Search.jsx";

function Contact({ contact, index, count, sorted, actions, onSendTo }) {
  const say = useSay();
  const { name } = contact;
  const key = contactKey(contact);
  return (
    <Row data-contact={key} text={`${name} `} grip={sorted && <Grip name={name} />}>
      {(fold) => (
        <>
          <Heart on={Boolean(contact.favourite)} label={`${name} is a favourite`} onToggle={() => actions.favourContact(contact, !contact.favourite)} />
          <Menu label={`More for ${name}`} items={[
            { label: "Send a file", action: () => onSendTo(key) },
            { label: contact.user ? "Copy account ID" : "Copy device key", action: async () => {
              await navigator.clipboard.writeText(key);
              say(`${name}'s code was copied.`);
            } },
            { label: "Move up", disabled: !sorted || index === 0, action: () => actions.moveContact(index, index - 1) },
            { label: "Move down", disabled: !sorted || index === count - 1, action: () => actions.moveContact(index, index + 1) },
            { label: "Remove", danger: true, action: () => actions.removeContact(contact, fold) },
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
      <Row key={person.user_id} data-person={personName(person)} text={
        <><strong>{personName(person)}</strong><small>{person.state === "asks" ? "wants to share files with you" : "has not accepted yet"}</small></>}>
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

export function Contacts({ contacts, people, actions, onSendTo }) {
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
    <section className="panel half" id="contacts-view">
      <div className="panel-head">
        <h2>People</h2>
        <Search label="Search contacts" hidden={contacts.length === 0} onSearch={setWanted} />
      </div>
      <p id="contacts-empty" className="meta" hidden={contacts.length > 0}>Add someone once, then send each other files whenever you like.</p>
      <Requests people={people} actions={actions} />
      <Rows id="contacts" still onMove={actions.moveContact} data-empty={contacts.length > 0 ? "Nobody by that name." : undefined}>
        {found.map((contact, index) => (
          <Contact key={contactKey(contact)} contact={contact} index={index} count={found.length} sorted={!sought}
            actions={actions} onSendTo={onSendTo} />
        ))}
      </Rows>
      <Form id="ask-form" buttonId="ask" button="Send request" action={ask}>
        <label htmlFor="person">Add a person</label>
        <input id="person" ref={person} autoComplete="off" autoCapitalize="none" spellCheck={false} placeholder="Their username or email address" />
        <p className="note">They have to accept before either of you can send files.</p>
      </Form>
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
