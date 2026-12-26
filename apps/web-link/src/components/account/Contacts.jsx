import { useRef } from "react";
import { contactKey } from "../../lib/account.js";
import { ActionButton } from "../ActionButton.jsx";
import { Grip, Row, Rows } from "../Rows.jsx";

export function Contacts({ contacts, actions }) {
  const name = useRef(null);
  const code = useRef(null);
  const add = async () => {
    await actions.addContact(name.current.value, code.current.value);
    name.current.value = "";
    code.current.value = "";
  };
  return (
    <section className="panel half">
      <h2>Contacts</h2>
      <p id="contacts-empty" className="meta" hidden={contacts.length > 0}>Files open only from your own devices and your contacts.</p>
      <Rows id="contacts" onMove={actions.moveContact}>
        {contacts.map((contact) => (
          <Row key={contactKey(contact)} data-contact={contactKey(contact)} text={`${contact.name} `} grip={<Grip name={contact.name} />}>
            {(fold) => <ActionButton action={() => actions.removeContact(contact, fold)}>Remove</ActionButton>}
          </Row>
        ))}
      </Rows>
      <div className="form">
        <label htmlFor="contact-name">Name</label>
        <input id="contact-name" ref={name} autoComplete="off" maxLength={128} />
        <label htmlFor="contact-code">Account ID or device key</label>
        <input id="contact-code" ref={code} autoComplete="off" spellCheck={false} />
        <ActionButton id="add-contact" action={add}>Add contact</ActionButton>
        <p className="note">Get the code from the person directly: whoever it belongs to is who you will be exchanging files with.</p>
      </div>
    </section>
  );
}
