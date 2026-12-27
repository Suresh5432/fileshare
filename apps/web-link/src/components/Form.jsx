import { useRef, useState } from "react";
import { useAction } from "../hooks/useAction.js";
import { CodeFold, useCodeFold } from "./CodeFold.jsx";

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

/// A form that may need a code sent by email first. `send` sends it and returns where to, or
/// `null` when none is needed; `action` then gets the typed code, and a function to await once
/// the code was accepted, which shows that it was. `children` are asked for
/// before, and keep what was typed; `then` is asked for with the code. `first` is what
/// the button reads before.
export function CodeForm({ id, buttonId, button, first = button, send, action, then, children }) {
  const code = useRef(null);
  const [sentTo, setSentTo] = useState(null);
  const [phase, check, setPhase] = useCodeFold();
  const submit = async () => {
    if (sentTo) {
      await check((accepted) => action(code.current.value, accepted));
      return;
    }
    const to = await send();
    if (to) setSentTo(to);
    else await action();
  };
  return (
    <>
      <Form id={id} buttonId={buttonId} button={sentTo ? button : first} action={submit}>
        <div className="form" hidden={Boolean(sentTo)}>{children}</div>
        {sentTo && (
          <>
            <label htmlFor={`${id}-code`}>Code from the email</label>
            <CodeFold id={`${id}-code`} ref={code} phase={phase} onType={() => setPhase("typing")} autoFocus />
            <p className="note">We sent 6 digits to {sentTo}. They work for 10 minutes. Look in the spam folder too.</p>
            {then}
          </>
        )}
      </Form>
      {sentTo && (
        <p className="link-row">
          <LinkButton action={send}>Send a new code</LinkButton>
          <button type="button" className="link" onClick={() => { setPhase("typing"); setSentTo(null); }}>Change what you typed</button>
        </p>
      )}
    </>
  );
}

function LinkButton({ action, children }) {
  const [run, busy] = useAction(action);
  return <button type="button" className="link" disabled={busy} onClick={() => run()}>{children}</button>;
}

/// The email address an account is made with.
export const ContactField = ({ id = "contact", ...rest }) => (
  <>
    <label htmlFor={id}>Email</label>
    <input id={id} name="contact" type="email" autoComplete="email" autoCapitalize="none" spellCheck={false} maxLength={254}
      placeholder="name@example.com" {...rest} />
  </>
);

/// Any name of an account. Password managers know it as the username.
export const NameField = ({ id = "name", ...rest }) => (
  <>
    <label htmlFor={id}>Email or username</label>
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
