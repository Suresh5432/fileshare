import { useRef, useState } from "react";
import { ActionButton } from "../ActionButton.jsx";
import { CodeForm, ContactField, Form, PasswordField, UsernameField } from "../Form.jsx";

function SetLogin({ actions }) {
  const contact = useRef(null);
  const username = useRef(null);
  const password = useRef(null);
  const typed = () => ({
    contact: contact.current.value, username: username.current.value, password: password.current.value,
  });
  return (
    <CodeForm id="login-form" buttonId="save-login" button="Save"
      send={() => actions.sendCode(typed())} action={(code) => actions.setLogin({ ...typed(), code })}>
      <ContactField ref={contact} id="login-contact" />
      <UsernameField ref={username} id="login-username" />
      <PasswordField ref={password} id="login-password" isNew />
    </CodeForm>
  );
}

function ChangePassword({ login, actions, onDone }) {
  const password = useRef(null);
  return (
    <Form id="login-form" buttonId="save-login" button="Change password" action={async () => {
      await actions.changePassword(login, password.current.value);
      onDone();
    }}>
      {/* Password managers look for the username. */}
      <UsernameField id="login-username" defaultValue={login.username} readOnly />
      <PasswordField ref={password} id="login-password" label="New password" isNew />
    </Form>
  );
}

function ChangeContact({ login, actions, onDone }) {
  const contact = useRef(null);
  return (
    <CodeForm id="contact-form" buttonId="save-contact" button="Save"
      send={() => actions.sendCode({ contact: contact.current.value })}
      action={async (code) => {
        await actions.changeContact(login, contact.current.value, code);
        onDone();
      }}>
      <ContactField ref={contact} id="login-contact" defaultValue={login.contact} />
    </CodeForm>
  );
}

/// Setting or changing what the account is signed in to with. `login` is `null` for an
/// account that has none yet, such as one made in an app.
export function Password({ login, actions }) {
  // "password" or "contact" while that is being changed.
  const [changing, setChanging] = useState(null);
  const done = () => setChanging(null);
  return (
    <section className="panel half" id="sign-in-details">
      <h2>Sign-in</h2>
      {login
        ? (
          <dl id="login-name" className="facts">
            <div><dt>Username</dt><dd>{login.username}</dd></div>
            <div><dt>Email</dt><dd>{login.contact}</dd></div>
          </dl>
        )
        : <p className="meta">Add an email address, a username and a password to open this account in any browser.</p>}
      {login && <p className="note">You can sign in with either one. Others only ever see your username.</p>}
      {login && !login.recoverable && (
        <p className="note">A forgotten password cannot be reset yet: that needs a confirmed email address.</p>
      )}
      {!login && <SetLogin actions={actions} />}
      {login && changing === "password" && <ChangePassword login={login} actions={actions} onDone={done} />}
      {login && changing === "contact" && <ChangeContact login={login} actions={actions} onDone={done} />}
      {login && !changing && (
        <div className="form">
          <ActionButton id="change-password" action={async () => setChanging("password")}>Change password</ActionButton>
          {login.vault && (
            <ActionButton id="change-contact" className="ghost" action={async () => setChanging("contact")}>Change email</ActionButton>
          )}
        </div>
      )}
    </section>
  );
}
