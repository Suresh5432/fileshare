import { useEffect, useRef, useState } from "react";
import { useAction } from "../../hooks/useAction.js";
import { MOST_LOOKUPS, canPick, fromGoogle, inviteLink, lookupsOf, pickContacts, readAddressBook, sortOut } from "../../lib/address-book.js";
import { goToGoogle, hasAnswer, takeAnswer } from "../../lib/google.js";
import { ActionButton } from "../ActionButton.jsx";
import { Avatar } from "../Avatar.jsx";

const SAID = { friend: "Friend", asked: "Request sent" };
const MOST_SHOWN = 100;

/// Shows who of someone's contacts is on Sharely: those at Google, those picked, or those
/// in a file. `open` once the account is.
export function FindContacts({ open: isOpen, people, me, actions }) {
  const file = useRef(null);
  const [picks, setPicks] = useState(false);
  const [google, setGoogle] = useState(null);
  const [found, setFound] = useState(null);
  const [skipped, setSkipped] = useState(0);
  // Read once the page runs: the built HTML knows no visitor.
  useEffect(() => setPicks(canPick()), []);
  const [look, busy] = useAction(async (load) => {
    const contacts = await load();
    if (contacts.length === 0) return;
    const wanted = lookupsOf(contacts);
    const checked = new Set(wanted.slice(0, MOST_LOOKUPS));
    const people = await actions.findContacts([...checked]);
    setSkipped(wanted.length - checked.size);
    setFound(sortOut(contacts.filter((one) => {
      const ids = lookupsOf([one]);
      return ids.length === 0 || ids.some((id) => checked.has(id));
    }), people));
  });
  useEffect(() => {
    if (!isOpen) return;
    actions.googleId().then(setGoogle).catch(() => {});
    // Back from Google, which was asked from here.
    if (hasAnswer()) {
      look(async () => {
        const answer = takeAnswer();
        if (answer.refused) throw new Error("Google was not connected.");
        const contacts = fromGoogle(await actions.googleContacts(answer));
        if (contacts.length === 0) throw new Error("There are no contacts with an email address or number in that Google account.");
        return contacts;
      });
    }
    // Once, when the account opens.
  }, [isOpen]);
  const open = async (event) => {
    const [chosen] = event.target.files;
    event.target.value = "";
    if (!chosen) return;
    look(async () => {
      const contacts = readAddressBook(await chosen.text());
      if (contacts.length === 0) throw new Error("No contacts were found in that file. Choose a .vcf or .csv file of contacts.");
      return contacts;
    });
  };
  // Since asking changes it.
  const stateOf = (one) => people.find(({ user_id: user }) => user === one.user_id)?.state ?? one.state;
  const choose = (
    <>
      {picks && <button type="button" id="pick-contacts" className={google ? "ghost" : undefined} disabled={busy} onClick={() => look(pickContacts)}>Choose contacts</button>}
      <label className="button ghost open-contacts">
        {picks ? "Open a contacts file instead" : "Open a contacts file"}
        <input ref={file} id="contacts-file" type="file" accept=".vcf,.csv,text/vcard,text/csv" disabled={busy} onChange={open} />
      </label>
    </>
  );
  return (
    <section id="find-contacts">
      <h3>Find friends from your contacts</h3>
      <p className="note">{google ? "Connect Google once, and Sharely finds which of your contacts are already here."
        : `See who already uses Sharely. ${picks ? "You choose which contacts to check." : "Save your contacts as a .vcf or .csv file from your phone, iCloud, Google or Outlook, and open it here."}`}</p>
      {google ? (
        <>
          <ActionButton id="connect-google" action={() => goToGoogle(google)}>{busy ? "Looking for friends…" : "Connect Google Contacts"}</ActionButton>
          <details><summary>Not using Google?</summary>{choose}</details>
        </>
      ) : choose}
      <p className="note">Their email addresses and numbers are sent to Sharely to look for accounts, and are not kept.{google && " Sharely's access to your Google contacts ends as soon as they are read."} Accounts use an email address for now, so a contact with only a phone number cannot be found yet.</p>
      {found && (
        <>
          {skipped > 0 && <p className="note">Only the first {MOST_LOOKUPS} addresses were checked.</p>}
          <h4>On Sharely</h4>
          {found.known.length === 0 && <p className="empty">None of these contacts was found.</p>}
          <ul className="found-contacts" id="contacts-found">
            {found.known.map((one) => (
              <li key={one.user_id}>
                <Avatar number={one.avatar} name={one.name} />
                <span><strong>{one.name}</strong><small>{one.username}</small></span>
                {SAID[stateOf(one)] ? <small>{SAID[stateOf(one)]}</small>
                  : <ActionButton aria-label={`Add ${one.name} as a friend`} action={() => actions.askPerson(one.username)}>{stateOf(one) === "asks" ? "Accept" : "Add"}</ActionButton>}
              </li>
            ))}
          </ul>
          {found.others.length > 0 && <h4>Not found on Sharely</h4>}
          <ul className="found-contacts" id="contacts-others">
            {found.others.slice(0, MOST_SHOWN).map((one) => (
              <li key={`${one.name} ${one.emails[0] ?? one.phones[0]}`}>
                <Avatar name={one.name} />
                <span><strong>{one.name}</strong><small>{one.emails[0] ?? one.phones[0]}</small></span>
                <a className="button ghost" href={inviteLink(one, location.origin, me)} aria-label={`Invite ${one.name}`}>Invite</a>
              </li>
            ))}
          </ul>
          {found.others.length > MOST_SHOWN && <p className="note">And {found.others.length - MOST_SHOWN} more.</p>}
        </>
      )}
    </section>
  );
}
