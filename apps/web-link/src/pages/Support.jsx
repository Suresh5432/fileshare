import { Document } from "../components/Document.jsx";
import { supportEmail } from "../lib/site.js";

export default function Support() {
  const email = supportEmail();
  return (
    <Document title="Support">
      <p>
        Write to <a href={`mailto:${email}`}>{email}</a>. Say which
        app you use (Android, iPhone, desktop or web) and its version from Settings.
        Do not send files or keys.
      </p>

      <h2>Common questions</h2>
      <p>
        <strong>A nearby device does not show up.</strong> Both devices must be on
        the same Wi-Fi network with the app open, and the network must allow devices
        to see each other.
      </p>
      <p>
        <strong>I lost a device.</strong> Open the Account tab on another device of
        the account and remove the lost one. It is signed out at once.
      </p>
      <p>
        <strong>I lost my only device.</strong> The account's keys existed only on
        that device, so files sent to it cannot be recovered. Start a new account,
        and ask for the old one to be deleted on the{" "}
        <a href="/account/delete">account deletion page</a>.
      </p>

      <h2>Your data</h2>
      <p>
        See the <a href="/privacy">privacy policy</a>, or{" "}
        <a href="/account/delete">delete your account</a>.
      </p>
    </Document>
  );
}
