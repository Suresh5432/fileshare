import { useRef, useState } from "react";
import { CodeForm, ContactField, Form, PasswordField, UsernameField } from "../Form.jsx";
import { useAction } from "../../hooks/useAction.js";
import { Toggle } from "../Toggle.jsx";
import { Menu } from "../Menu.jsx";

function SetLogin({ actions }) {
  const contact = useRef(null);
  const username = useRef(null);
  const password = useRef(null);
  const typed = () => ({
    contact: contact.current.value, username: username.current.value, password: password.current.value,
  });
  return (
    <CodeForm id="login-form" buttonId="save-login" button="Save"
      send={() => actions.sendCode(typed())} action={(code, accepted) => actions.setLogin({ ...typed(), code }, accepted)}>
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
      action={async (code, accepted) => {
        await actions.changeContact(login, contact.current.value, code, accepted);
        onDone();
      }}>
      <ContactField ref={contact} id="login-contact" defaultValue={login.contact} />
    </CodeForm>
  );
}

/// Setting or changing what the account is signed in to with. `login` is `null` for an
/// account that has none yet, such as one made in an app.
export function Password({ login, findable, actions }) {
  const [setFindable, busy] = useAction(actions.setFindable);
  // "password" or "contact" while that is being changed.
  const [changing, setChanging] = useState(null);
  const done = () => setChanging(null);
  return (
    <section className="panel half" id="sign-in-details">
      <div className="panel-head">
        <h2>Sign-in</h2>
        <Menu label="Change your sign-in, or delete the account" items={[
          ...(login ? [{ label: "Change password", action: () => setChanging("password") }] : []),
          ...(login?.vault ? [{ label: "Change email", action: () => setChanging("contact") }] : []),
          { label: "Delete this account", danger: true, action: () => location.assign("/account/delete") },
        ]} />
      </div>
      {login
        ? (
          <dl id="login-name" className="facts">
            <div><dt>Username</dt><dd>{login.username}</dd></div>
            <div><dt>Email</dt><dd>{login.contact}</dd></div>
          </dl>
        )
        : <p className="meta">Add an email address, a username and a password to open this account in any browser.</p>}
      {login && <p className="note">You can sign in with either one. Others only ever see your username.</p>}
      {login && (
        <div className="form">
          <Toggle id="findable" label="Let people find me by my email" note="Those who have it in their contacts see your username. Off, only your username finds you."
            checked={Boolean(findable)} disabled={busy} onChange={({ target }) => setFindable(target.checked)} />
        </div>
      )}
      {login && !login.recoverable && (
        <p className="note">A forgotten password cannot be reset yet: that needs a confirmed email address.</p>
      )}
      {!login && <SetLogin actions={actions} />}
      {login && changing === "password" && <ChangePassword login={login} actions={actions} onDone={done} />}
      {login && changing === "contact" && <ChangeContact login={login} actions={actions} onDone={done} />}
      {login && changing && <p className="link-row"><button type="button" id="keep-login" className="link" onClick={done}>Cancel</button></p>}
    </section>
  );
}
