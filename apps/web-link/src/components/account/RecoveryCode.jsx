import { useSay } from "../../hooks/useMessages.jsx";
import { ActionButton } from "../ActionButton.jsx";

/// The recovery code, shown once: the server has no copy it could show again.
export function RecoveryCode({ code, done, onDone }) {
  const say = useSay();
  return (
    <section id="recovery" className="form">
      <h3>Save your recovery code</h3>
      <p className="meta">If you forget your password, this code is the only way to set a new one. Nobody at Sharely can reset it for you.</p>
      <code id="recovery-code">{code}</code>
      <ActionButton action={async () => {
        await navigator.clipboard.writeText(code);
        say("Recovery code copied. Keep it somewhere safe.");
      }}>Copy code</ActionButton>
      <ActionButton id="recovery-saved" action={async () => onDone()}>{done}</ActionButton>
    </section>
  );
}
