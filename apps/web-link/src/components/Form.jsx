import { useState } from "react";
import { useAction } from "../hooks/useAction.js";

/// A form whose button, or the Enter key, runs `action`. A real form, so password
/// managers can fill it and offer to save. What is typed is read from the fields when it
/// is sent, so it never becomes part of React's state.
export function Form({ id, action, button, buttonId, children }) {
  const [run, busy] = useAction(action);
  return (
    <form id={id} className="form" noValidate onSubmit={(event) => { event.preventDefault(); run(); }}>
      {children}
      <button id={buttonId} type="submit" disabled={busy}>{button}</button>
    </form>
  );
}

export const UsernameField = ({ id = "username", ...rest }) => (
  <>
    <label htmlFor={id}>Username</label>
    <input id={id} name="username" autoComplete="username" autoCapitalize="none" spellCheck={false} maxLength={30} {...rest} />
  </>
);

/// The email address or phone number an account is made with.
export const ContactField = ({ id = "contact", ...rest }) => (
  <>
    <label htmlFor={id}>Email or phone number</label>
    <input id={id} name="contact" autoComplete="email" autoCapitalize="none" spellCheck={false} maxLength={254}
      placeholder="Email, or +91 98765 43210" {...rest} />
  </>
);

/// Any name of an account. Password managers know it as the username.
export const NameField = ({ id = "name", ...rest }) => (
  <>
    <label htmlFor={id}>Email, phone number or username</label>
    <input id={id} name="username" autoComplete="username" autoCapitalize="none" spellCheck={false} maxLength={254} {...rest} />
  </>
);

/// A password that can be shown while typing. `isNew` ones are offered by the browser.
export function PasswordField({ id = "password", label = "Password", isNew = false, ...rest }) {
  const [shown, setShown] = useState(false);
  return (
    <>
      <label htmlFor={id}>{label}</label>
      <div className="password">
        <input id={id} name="password" type={shown ? "text" : "password"} autoCapitalize="none" spellCheck={false}
          autoComplete={isNew ? "new-password" : "current-password"} {...rest} />
        <button type="button" aria-pressed={shown} aria-controls={id} aria-label="Show password"
          onClick={() => setShown(!shown)}>{shown ? "Hide" : "Show"}</button>
      </div>
    </>
  );
}
