import { useSay } from "../../hooks/useMessages.jsx";
import { contactKey } from "../../lib/account.js";
import { Avatar } from "../Avatar.jsx";
import { Heart } from "../Heart.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { Menu } from "../Menu.jsx";
import { Grip, Row, Rows } from "../Rows.jsx";

function Contact({ contact, index, count, sorted, actions, onSendTo }) {
  const say = useSay();
  const { name } = contact;
  const key = contactKey(contact);
  return (
    <Row data-contact={key} picture={<Avatar name={name} />} text={<strong>{name}</strong>} grip={sorted && <Grip name={name} />}>
      {(fold) => (
        <>
          <button type="button" className="send-contact" onClick={() => onSendTo(key)}>Send</button>
          <HoldButton className="ghost remove" aria-label={`Remove ${name}`} action={() => actions.removeContact(contact, fold)}
            onArm={() => say(`Press again to remove ${name}. You will not be able to send each other files until one of you adds the other again.`, false, "passing")}>Remove</HoldButton>
          <Heart on={Boolean(contact.favourite)} label={`${name} is a favourite`} onToggle={() => actions.favourContact(contact, !contact.favourite)} />
          <Menu label={`More for ${name}`} items={[
            { label: contact.user ? "Copy account ID" : "Copy device key", action: async () => {
              await navigator.clipboard.writeText(key);
              say(`${name}'s code was copied.`, false, "passing");
            } },
            { label: "Move up", disabled: !sorted || index === 0, action: () => actions.moveContact(contact, -1) },
            { label: "Move down", disabled: !sorted || index === count - 1, action: () => actions.moveContact(contact, 1) },
          ]} />
        </>
      )}
    </Row>
  );
}

/// People added by a code: files can be sent to them, but there is no chat. `wanted` is
/// what is searched for, or null to list none.
export function Contacts({ contacts, wanted, actions, onSendTo }) {
  const found = wanted === null ? [] : contacts.filter(({ name }) => name.toLowerCase().includes(wanted));
  return (
    <section className="other-contacts" hidden={found.length === 0}>
      <h3>For files only</h3>
      <Rows id="contacts" still onMove={(from, to) => actions.moveContact(found[from], to - from, found)}>
        {found.map((contact, index) => (
          <Contact key={contactKey(contact)} contact={contact} index={index} count={found.length} sorted={!wanted} actions={actions} onSendTo={onSendTo} />
        ))}
      </Rows>
    </section>
  );
}
