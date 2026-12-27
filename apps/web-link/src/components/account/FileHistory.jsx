import { useEffect, useState } from "react";
import { badge, formatDay } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { ActionButton } from "../ActionButton.jsx";
import { Menu } from "../Menu.jsx";
import { Row, Rows } from "../Rows.jsx";

const SOME = 10;
const WORDS = {
  sent: {
    title: "Sent files", with: "To", none: "Nothing sent yet.",
    about: "What you sent from this browser, and to whom.", clear: "Clear what you sent?",
  },
  received: {
    title: "Received files", with: "From", none: "Nothing received yet.",
    about: "What you saved in this browser, and who sent it.", clear: "Clear what you received?",
  },
};

/// What was sent, or received, before. `shown` while its screen is: the list may have grown
/// in another tab.
export function FileHistory({ view: { open, files }, direction, shown, actions }) {
  useEffect(() => { if (open && shown) actions.showFiles().catch(() => {}); }, [open, shown, actions]);
  const [all, setAll] = useState(false);
  const [asking, setAsking] = useState(false);
  const mine = files.filter((one) => one.direction === direction);
  const words = WORDS[direction];
  useEffect(() => { if (mine.length === 0) setAsking(false); }, [mine.length]);
  return (
    <section className="panel moved-files" id={`${direction}-files`}>
      <div className="panel-head">
        <div>
          <h2>{words.title}</h2>
          <p className="meta">{words.about} Only this browser keeps the list, encrypted, until you sign out.</p>
        </div>
        <Menu label={`More for ${words.title.toLowerCase()}`} items={[
          { label: "Clear history", danger: true, disabled: mine.length === 0, action: () => setAsking(true) },
        ]} />
      </div>
      {asking && mine.length > 0 && (
        <div className="ask-delete" role="alertdialog" aria-label={words.clear}>
          <p><strong>{words.clear}</strong> The files themselves are not deleted.</p>
          <ActionButton className="ghost" action={async () => setAsking(false)}>Keep</ActionButton>
          <ActionButton className="danger clear-files" action={() => actions.clearFiles(direction)}>Clear</ActionButton>
        </div>
      )}
      <p className="empty" hidden={mine.length > 0}>{words.none}</p>
      <Rows still>
        {mine.slice(0, all ? undefined : SOME).map(({ id, name, size, who, at }) => (
          <Row key={id} picture={<span className="badge" aria-hidden="true">{badge(name)}</span>}
            text={<><strong>{name}</strong><small>{`${words.with} ${who ?? "a link"} · ${formatBytes(size)} · ${formatDay(new Date(at))}`}</small></>}>
            {(fold) => (
              <Menu label={`More for ${name}`} items={[
                { label: "Remove from history", danger: true, action: async () => { await fold(); await actions.removeFile(id); } },
              ]} />
            )}
          </Row>
        ))}
      </Rows>
      {mine.length > SOME && (
        <div className="form"><button type="button" className="ghost" onClick={() => setAll(!all)}>{all ? "Show fewer" : `Show all ${mine.length}`}</button></div>
      )}
    </section>
  );
}
