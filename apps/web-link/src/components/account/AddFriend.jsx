import { useRef } from "react";
import { ActionButton } from "../ActionButton.jsx";
import { Form } from "../Form.jsx";
import { BackIcon } from "../Icons.jsx";
import { FindContacts } from "./FindContacts.jsx";

/// Asks someone to be a friend, in place of the list of chats.
export function AddFriend({ hidden, open, people, me, actions, onClose }) {
  const person = useRef(null);
  const name = useRef(null);
  const code = useRef(null);
  const ask = async () => {
    await actions.askPerson(person.current.value);
    person.current.value = "";
    onClose();
  };
  const add = async () => {
    await actions.addContact(name.current.value, code.current.value);
    name.current.value = "";
    code.current.value = "";
  };
  return (
    <div className="pane" hidden={hidden}>
      <header className="pane-head">
        <button type="button" className="icon" aria-label="Back to the chats" onClick={onClose}><BackIcon /></button>
        <h2>Add a friend</h2>
      </header>
      <div className="pane-body padded">
        <Form id="ask-form" buttonId="ask" button="Send request" action={ask}>
          <label htmlFor="person">Username or email address</label>
          <input id="person" ref={person} autoComplete="off" autoCapitalize="none" spellCheck={false} />
          <p className="note">They get a request. Once they accept, you can chat and send files.</p>
        </Form>
        <FindContacts open={open} people={people} me={me} actions={actions} />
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
      </div>
    </div>
  );
}
