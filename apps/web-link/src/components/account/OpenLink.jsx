import { useRef } from "react";
import { useAction } from "../../hooks/useAction.js";
import { calm } from "../../lib/gestures.js";
import { linkIn } from "../../lib/sharely-link-core.js";
import { Form } from "../Form.jsx";
import { ScanButton } from "../Scanner.jsx";

/// Getting the file behind a link someone sent, without leaving the page. It goes to the
/// inbox; a scanned one is also saved at once.
export function OpenLink({ actions }) {
  const typed = useRef(null);
  const open = async (text) => {
    const file = await actions.openLink(text);
    document.getElementById("waiting").scrollIntoView({ block: "start", behavior: calm() ? "auto" : "smooth" });
    return file;
  };
  const enter = async () => {
    await open(typed.current.value);
    typed.current.value = "";
  };
  const [scanned] = useAction(async (text) => actions.saveLinked(await open(text)));
  const readable = (text) => {
    try {
      linkIn(text, location.origin);
      return text;
    } catch {
      return null;
    }
  };
  return (
    <section className="panel" id="open-link">
      <h2>Got a link?</h2>
      <p className="meta">Paste the link someone sent you and its file goes to your inbox. Scan its QR code and it is saved at once too.</p>
      <Form id="link-form" buttonId="find-link" button="Open link" action={enter}>
        <label htmlFor="their-link">Link</label>
        <input id="their-link" ref={typed} type="text" inputMode="url" placeholder="Paste the whole link" autoComplete="off" autoCapitalize="none" spellCheck={false} />
      </Form>
      <ScanButton id="scan-link" label="Camera, looking for the QR code of a link" read={readable} onFound={scanned}
        other="That is not the QR code of a shared file.">Scan a QR code</ScanButton>
    </section>
  );
}
