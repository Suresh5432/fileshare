import { useRef, useState } from "react";
import { ActionButton } from "../ActionButton.jsx";
import { ContactField, Form, PasswordField, UsernameField } from "../Form.jsx";
import { RecoveryCode } from "./RecoveryCode.jsx";

/// Setting or changing what the account is signed in to with. `login` is `null` for an
/// account that has none yet, such as one made in an app.
export function Password({ login, actions }) {
  const contact = useRef(null);
  const username = useRef(null);
  const password = useRef(null);
  const [code, setCode] = useState(null);
  // "password" or "contact" while that is being changed.
  const [changing, setChanging] = useState(null);
  const save = async () => {
    const typed = password.current.value;
    setCode(login ? await actions.changePassword(login, typed) : await actions.setLogin({
      contact: contact.current.value, username: username.current.value, password: typed,
    }));
    setChanging(null);
  };
  const saveContact = async () => {
    await actions.changeContact(login, contact.current.value);
    setChanging(null);
  };
  return (
    <section className="panel half" id="sign-in-details">
      <h2>Sign-in</h2>
      {login
        ? <p id="login-name">You sign in as <strong>{login.username}</strong> or <strong>{login.contact}</strong>.</p>
        : <p className="meta">Add an email address or phone number, a username and a password to open this account in any browser.</p>}
      {code && <RecoveryCode code={code} done="I saved it" onDone={() => setCode(null)} />}
      {!code && (!login || changing === "password") && (
        <Form id="login-form" buttonId="save-login" button={login ? "Change password" : "Save"} action={save}>
          {!login && <ContactField ref={contact} id="login-contact" />}
          {/* Also when only the password changes: password managers look for it. */}
          <UsernameField ref={username} id="login-username" defaultValue={login?.username} readOnly={Boolean(login)} />
          <PasswordField ref={password} id="login-password" label={login ? "New password" : "Password"} isNew />
        </Form>
      )}
      {!code && login && changing === "contact" && (
        <Form id="contact-form" buttonId="save-contact" button="Save" action={saveContact}>
          <ContactField ref={contact} id="login-contact" defaultValue={login.contact} />
        </Form>
      )}
      {!code && login && !changing && (
        <div className="form">
          <ActionButton id="change-password" action={async () => setChanging("password")}>Change password</ActionButton>
          {login.vault && (
            <>
              <ActionButton id="change-contact" className="ghost" action={async () => setChanging("contact")}>Change email or phone</ActionButton>
              <ActionButton id="new-code" action={async () => setCode(await actions.replaceRecoveryCode(login))}>New recovery code</ActionButton>
            </>
          )}
        </div>
      )}
    </section>
  );
}
