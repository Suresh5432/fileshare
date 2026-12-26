import { useRef } from "react";
import { codeIn, connectionIn, readConnection, readRoom, spaced } from "../../lib/nearby.js";
import { useAction } from "../../hooks/useAction.js";
import { Form } from "../Form.jsx";
import { ScanButton } from "../Scanner.jsx";

/// Finding one receiver by the code on their Receive screen, typed or scanned. A scan also
/// says to send, which `onScan` hears of; `sends` until that is done. The ID of a
/// connection joins that instead.
export function ReceiveCode({ radar, nearby, person, sends, onScan }) {
  const typed = useRef(null);
  const find = (code) => {
    if (radar.linked) throw new Error("You are connected with someone. Leave the connection first, or give them its ID.");
    if (code === radar.room) throw new Error("That is your own code. Type the one on the other person's Receive screen.");
    radar.setWanted(true);
    radar.seek(code);
  };
  const enter = async () => {
    const connection = readConnection(typed.current.value);
    const code = readRoom(typed.current.value);
    if (connection) await nearby.enter(connection);
    else if (code) find(code);
    else throw new Error("A receive code has 6 letters and numbers, and a connection ID has 10. I, O, 0 and 1 are never in them.");
    typed.current.value = "";
  };
  const [scanned] = useAction(async (code) => {
    if (readConnection(code)) {
      await nearby.enter(code);
      return;
    }
    find(code);
    onScan();
  });
  const { sought, holders } = radar;
  const there = holders.length;
  return (
    <div className="receive-code" id="receive-code">
      <Form id="code-form" buttonId="find-code" button="Find" action={enter}>
        <label htmlFor="their-code">Or enter their receive code or connection ID</label>
        <input id="their-code" ref={typed} placeholder="ABC 234" autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={14} />
      </Form>
      <ScanButton id="scan-code" label="Camera, looking for a receive code" read={(text) => codeIn(text) ?? connectionIn(text)} onFound={scanned}
        other="That is not a receive code. Theirs is on their Receive screen.">Scan their QR code</ScanButton>
      <p className="note" id="code-status" role="status">
        {!sought ? "A receive code is on their Receive screen, a connection ID on their Connection page."
          : there === 0 ? `Looking for ${spaced(sought)}… They need Sharely open on Receive.`
            : there === 1 ? `Found ${person ?? "them"}. ${sends ? "Choose a file, and it is sent at once." : "Choose a file and press Send."}` : "Several people are using this code. Press the right one on the radar."}
        {sought && <> <button type="button" id="forget-code" className="link-button" onClick={() => radar.seek(null)}>Forget this code</button></>}
      </p>
    </div>
  );
}
