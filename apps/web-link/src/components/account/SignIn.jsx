import { useEffect, useRef, useState } from "react";
import { PASSWORD_LENGTH } from "../../lib/login.js";
import { ActionButton } from "../ActionButton.jsx";
import { Decoded } from "../Decoded.jsx";
import { ContactField, Form, NameField, PasswordField, UsernameField } from "../Form.jsx";
import { HoldButton } from "../HoldButton.jsx";
import { Qr } from "../Qr.jsx";
import { Row, Rows } from "../Rows.jsx";
import { Scene } from "../Scene.jsx";
import { Segmented } from "../Segmented.jsx";
import { GuestShare } from "./GuestShare.jsx";
import { RecoveryCode } from "./RecoveryCode.jsx";

const MODES = { share: "Share", signin: "Sign in", create: "Create account" };

function PasswordSignIn({ actions, onMode }) {
  const name = useRef(null);
  const password = useRef(null);
  return (
    <>
      <Form id="signin-form" buttonId="signin" button="Sign in"
        action={() => actions.signIn(name.current.value, password.current.value)}>
        <NameField ref={name} />
        <PasswordField ref={password} />
      </Form>
      <p className="link-row">
        <button type="button" className="link" onClick={() => onMode("recover")}>Forgot your password?</button>
        <button type="button" className="link" onClick={() => onMode("app")}>Use an account from the app</button>
      </p>
    </>
  );
}

function CreateAccount({ actions }) {
  const contact = useRef(null);
  const username = useRef(null);
  const password = useRef(null);
  return (
    <Form id="create-form" buttonId="create" button="Create account"
      action={() => actions.create({
        contact: contact.current.value, username: username.current.value, password: password.current.value,
      })}>
      <ContactField ref={contact} />
      <UsernameField ref={username} />
      <PasswordField ref={password} isNew aria-describedby="password-note" />
      <p id="password-note" className="note">At least {PASSWORD_LENGTH} characters. It locks your files' key, so only you can open them.</p>
    </Form>
  );
}

function Recover({ actions, onMode }) {
  const name = useRef(null);
  const code = useRef(null);
  const password = useRef(null);
  return (
    <>
      <Form id="recover-form" buttonId="recover" button="Set password and sign in"
        action={() => actions.recover(name.current.value, code.current.value, password.current.value)}>
        <NameField ref={name} />
        <label htmlFor="old-code">Recovery code</label>
        <input id="old-code" ref={code} autoComplete="off" autoCapitalize="none" spellCheck={false} placeholder="Shown when you made the account" />
        <PasswordField ref={password} label="New password" isNew />
      </Form>
      <p className="note">No code? In a browser that is still signed in, you can set a new password under “Sign-in”.</p>
      <Back onMode={onMode} />
    </>
  );
}

function JoinFromApp({ actions, onMode }) {
  const user = useRef(null);
  return (
    <>
      <p className="meta">For an account made in the Sharely app on a phone or computer, which has no password yet. You can set one here afterwards.</p>
      <Form id="join-form" buttonId="join" button="Continue" action={() => actions.join(user.current.value)}>
        <label htmlFor="user">Account ID</label>
        <input id="user" ref={user} autoComplete="off" autoCapitalize="none" spellCheck={false} placeholder="In the app, under Account" />
      </Form>
      <Back onMode={onMode} />
    </>
  );
}

const Back = ({ onMode }) => (
  <p className="link-row"><button type="button" className="link" onClick={() => onMode("signin")}>Back to sign in</button></p>
);

/// The account has no place left for this browser: let the visitor free one.
const Full = ({ devices, actions }) => (
  <section id="full" className="form">
    <p className="meta">Your plan's device limit is reached. Remove one you no longer use, and you are signed in here.</p>
    <Rows>
      {devices.map((device) => (
        <Row key={device.id} data-device={device.id} text={`${device.name} `}>
          {(fold) => <HoldButton action={() => actions.makeRoom(device, fold)}>Hold to remove</HoldButton>}
        </Row>
      ))}
    </Rows>
    <button type="button" onClick={actions.passGate}>Cancel</button>
  </section>
);

const Waiting = ({ waiting, actions }) => (
  <section id="request-form" className="form">
    <Qr id="request-qr" text={waiting.request} label="Join request as a QR code" />
    <label htmlFor="request">Join request</label>
    <textarea id="request" rows={6} readOnly value={waiting.request} />
    <p className="note">On a device already in the account, open Account in Sharely and scan the code, or paste the request. Approve it only if that device shows the fingerprint <code id="fingerprint">{waiting.fingerprint}</code>.</p>
    <ActionButton id="finish" action={actions.finishJoining}>I approved it</ActionButton>
  </section>
);

/// A browser that is already in the account opens it by itself.
function Resume({ problem, actions }) {
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    // What went wrong is in `problem`.
    actions.resume().catch(() => {});
  }, [actions]);
  return (
    <section id="resume" className="form">
      <p className="meta">{problem ?? "Opening your account…"}</p>
      {problem && <ActionButton id="retry" action={actions.resume}>Try again</ActionButton>}
    </section>
  );
}

const TITLES = {
  share: "Share a file", signin: "Welcome back", create: "Create your account", recover: "Set a new password", app: "Use an account from the app",
};

/// Whatever stands between the visitor and the account.
function Gate({ stored, gate, guest, actions }) {
  // The links to this page say whether someone came to send a file or to sign in.
  const [mode, setMode] = useState(() => (location.hash === "#send-view" ? "share" : "signin"));
  if (gate.code) {
    return <><h2>Welcome to Sharely</h2><RecoveryCode code={gate.code} done="I saved it, continue" onDone={actions.passGate} /></>;
  }
  if (gate.full) return <><h2>Too many devices</h2><Full devices={gate.full} actions={actions} /></>;
  if (stored?.waiting) return <><h2>Approve this browser</h2><Waiting waiting={stored.waiting} actions={actions} /></>;
  if (stored) return <><h2>Welcome back</h2><Resume problem={gate.problem} actions={actions} /></>;
  return (
    <>
      <h2>{TITLES[mode]}</h2>
      {mode in MODES && <Segmented label="What to do" choices={MODES} value={mode} onChoose={setMode} />}
      {mode === "share" && <GuestShare {...guest} actions={actions} />}
      {mode === "signin" && <PasswordSignIn actions={actions} onMode={setMode} />}
      {mode === "create" && <CreateAccount actions={actions} />}
      {mode === "recover" && <Recover actions={actions} onMode={setMode} />}
      {mode === "app" && <JoinFromApp actions={actions} onMode={setMode} />}
    </>
  );
}

export function SignIn({ hidden, stored, gate, guest, actions }) {
  return (
    <div className="auth" hidden={hidden}>
      <div className="auth-art">
        <p className="eyebrow">Send. Receive. Anywhere.</p>
        <h2>Share anything. <Decoded className="gradient-text">Anywhere.</Decoded></h2>
        <p className="lead">Your files, seamlessly connected across every device.</p>
        <Scene />
      </div>
      {/* Its forms go once the account is open, and what was typed in them too. Until
          the browser's storage has been read there is nothing to ask. */}
      <div className="card">
        {!hidden && stored !== undefined && <Gate stored={stored} gate={gate} guest={guest} actions={actions} />}
      </div>
    </div>
  );
}
