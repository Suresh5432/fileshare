import { useRef } from "react";
import { ActionButton } from "../ActionButton.jsx";
import { Decoded } from "../Decoded.jsx";
import { Qr } from "../Qr.jsx";
import { Scene } from "../Scene.jsx";

function intro(stored) {
  if (stored === undefined) return "";
  if (stored?.waiting) return "Approve this browser on a device already in the account.";
  if (stored) return "This browser remembers its device. Sign in, or enter another device's seed.";
  return "Add this browser to your account, start a new one, or sign in with the seed of a device already in it.";
}

/// Joining, waiting for approval, or signing in: what the stored key allows. Fields are
/// read when a button is pressed, so a typed seed never becomes part of React's state.
export function SignIn({ hidden, stored, actions }) {
  const name = useRef(null);
  const user = useRef(null);
  const seed = useRef(null);
  const waiting = stored?.waiting;
  return (
    <div className="auth" hidden={hidden}>
      <div className="auth-art">
        <p className="eyebrow">Send. Receive. Anywhere.</p>
        <h2>Share anything. <Decoded className="gradient-text">Anywhere.</Decoded></h2>
        <p className="lead">Your files, seamlessly connected across every device.</p>
        <Scene />
      </div>

      <div className="card">
        <h2>Get started</h2>
        <p id="intro" className="meta">{intro(stored)}</p>

        <section id="join-form" className="form" hidden={stored !== null}>
          <label htmlFor="device-name">Name for this browser</label>
          <input id="device-name" ref={name} autoComplete="off" maxLength={64} defaultValue="Web browser" />
          <ActionButton id="create" action={() => actions.create(name.current.value)}>Create a new account</ActionButton>
          <p className="note">Or add this browser to an account you already have:</p>
          <label htmlFor="user">Account ID</label>
          <input id="user" ref={user} autoComplete="off" spellCheck={false} placeholder="On your other device, under Account" />
          <ActionButton id="join" action={() => actions.join(user.current.value, name.current.value)}>Make join request</ActionButton>
        </section>

        <section id="request-form" className="form" hidden={!waiting}>
          <Qr id="request-qr" text={waiting?.request} label="Join request as a QR code" />
          <label htmlFor="request">Join request</label>
          <textarea id="request" rows={6} readOnly value={waiting?.request ?? ""} />
          <p className="note">On a device already in the account, open Account in Sharely and scan the code, or paste the request. Approve it only if that device shows the fingerprint <code id="fingerprint">{waiting?.fingerprint}</code>.</p>
          <ActionButton id="finish" action={actions.finishJoining}>I approved it</ActionButton>
        </section>

        <section id="signin-form" className="form" hidden={stored === undefined || Boolean(waiting)}>
          <label htmlFor="seed">Device seed <span className="optional">(128 hex characters)</span></label>
          <input id="seed" ref={seed} type="password" autoComplete="off" spellCheck={false} />
          <ActionButton id="signin" action={() =>
            actions.signIn(seed.current.value, () => { seed.current.value = ""; })}>Sign in</ActionButton>
        </section>
      </div>
    </div>
  );
}
