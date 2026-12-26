import { useState } from "react";
import { Document } from "../components/Document.jsx";

/// Send the request, and return the reference to quote to support.
async function requestDeletion(fields) {
  const response = await fetch("/v1/deletion-requests", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      contact: fields.get("contact"),
      account_hint: fields.get("account_hint"),
      details: fields.get("details"),
    }),
  });
  const body = await response.json().catch(() => ({}));
  if (response.status === 201 && typeof body.reference === "string") return body.reference;
  if (response.status === 429) throw new Error("Too many requests from here. Try again later.");
  throw new Error(body.error || `The request failed (${response.status}).`);
}

export default function DeleteAccount() {
  const [status, setStatus] = useState({ text: "", error: false });
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState(false);
  const submit = async (event) => {
    event.preventDefault();
    const fields = new FormData(event.currentTarget);
    setStatus({ text: "Sending…", error: false });
    setBusy(true);
    try {
      const reference = await requestDeletion(fields);
      setSent(true);
      setStatus({
        text: `Request received. Your reference is ${reference}. Support will write to the address you gave.`,
        error: false,
      });
    } catch (error) {
      setStatus({
        text: error instanceof TypeError ? "Could not reach the server. Try again." : error.message,
        error: true,
      });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Document title="Delete your account">
      <h2>In the app</h2>
      <p>
        Open Sharely, go to the <strong>Account</strong> tab and choose{" "}
        <strong>Delete account</strong>. Your device confirms it and the account is
        deleted at once, on the server and on that device.
      </p>

      <h2>What is deleted</h2>
      <p>
        Everything the Sharely server holds for the account: its devices and their
        sign-ins, files waiting in the mailbox, share links, files kept for synced
        folders, clipboard items, synced notes and folders, push registrations and
        the account's plan. Files are end-to-end encrypted, so the server never held
        them in readable form. A subscription bought through an app store must also
        be cancelled in that store.
      </p>

      <h2>Without the app</h2>
      <p>
        If you no longer have the app, send a request. It does not delete anything
        by itself: support checks that the account is yours, deletes it and writes
        back to the address you give.
      </p>
      <form id="request" className="form" hidden={sent} onSubmit={submit}>
        <label htmlFor="contact">Email address to answer</label>
        <input id="contact" name="contact" type="email" required maxLength={254}
               autoComplete="email" />

        <label htmlFor="hint">Anything that identifies the account <span className="optional">(optional)</span></label>
        <input id="hint" name="account_hint" type="text" maxLength={300}
               placeholder="User id or device fingerprint from the Account tab, store order number" />

        <label htmlFor="details">Details <span className="optional">(optional)</span></label>
        <textarea id="details" name="details" rows={4} maxLength={2000} />

        <button id="send" type="submit" disabled={busy}>Send request</button>
      </form>
      <p id="status" className={`status${status.error ? " error" : ""}`} aria-live="polite">{status.text}</p>

      <p className="note">
        The address and details are kept only to handle the request, and are deleted
        30 days after it is closed.
      </p>
    </Document>
  );
}
