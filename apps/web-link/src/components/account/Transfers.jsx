import { useEffect, useState, useSyncExternalStore } from "react";
import { badge, formatDay } from "../../lib/format.js";
import { formatBytes } from "../../lib/sharely-link-core.js";
import { Check } from "../Icons.jsx";
import { Odometer } from "../Odometer.jsx";
import { Segmented } from "../Segmented.jsx";

const NOTHING = { card: null, history: [] };
const useTransfers = (transfers) =>
  useSyncExternalStore(transfers.subscribe, transfers.getState, () => NOTHING);

/// The transfer under way, or how the last one ended.
export function TransferCard({ transfers }) {
  const { card } = useTransfers(transfers);
  if (!card) return null;
  const { name, percent, detail, paused, result } = card;
  const look = result === "done" ? "done" : result ? "failed" : paused ? "paused" : "";
  return (
    <section className={`panel ${look}`} id="transfer" aria-label="Transfer in progress">
      <div className="transfer">
        <span className="badge" id="transfer-badge" aria-hidden="true">{badge(name)}</span>
        <div className="transfer-text">
          <strong id="transfer-name">{name}</strong>
          <span id="transfer-detail">{detail}</span>
        </div>
        <Odometer id="transfer-percent" className="transfer-percent" text={`${percent}%`} />
        <Check />
      </div>
      <div className="progress" id="transfer-progress" role="progressbar" aria-label="Transfer" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
        <div id="transfer-bar" className="bar" style={{ width: `${percent}%` }} />
      </div>
      <div className="transfer-buttons" id="transfer-buttons" hidden={Boolean(result)}>
        <button id="transfer-pause" className="ghost" type="button" onClick={transfers.togglePause}>{paused ? "Resume" : "Pause"}</button>
        <button id="transfer-cancel" className="ghost" type="button" onClick={transfers.cancel}>Cancel</button>
      </div>
    </section>
  );
}

const FILTERS = { all: "All", sent: "Sent", received: "Received" };
const RESULTS = { done: "Complete", failed: "Failed", cancelled: "Cancelled" };

/// When the page was loaded: what the browser kept from before is older.
const OPENED = Date.now();
const BEFORE = 10;

/// What moved since the page was opened and, with an account, the newest of what this browser
/// kept from before (`files`, which `onShow` loads).
export function RecentTransfers({ transfers, kept, files = [], onShow }) {
  const { history } = useTransfers(transfers);
  const [filter, setFilter] = useState("all");
  useEffect(() => { onShow?.().catch(() => {}); }, [onShow]);
  const fits = ({ direction }) => filter === "all" || direction === filter;
  const rows = history.filter(fits);
  const before = files.filter((one) => one.at < OPENED && fits(one)).slice(0, BEFORE);
  return (
    <section className="panel" id="history">
      <div className="panel-head">
        <div>
          <h2>Recent transfers</h2>
          <p className="meta">{kept ? <>What you sent and received in this browser. The full lists are under <a href="/l/dashboard#send-view">Send</a> and <a href="/l/dashboard#receive">Receive</a>. Files moved with the phone app or another browser are not listed here.</> : "Since you opened this page. The list is not saved, so no file names are left behind."}</p>
        </div>
        <Segmented label="Show" choices={FILTERS} value={filter} onChoose={setFilter} />
      </div>
      <p id="history-empty" className="empty" hidden={rows.length + before.length > 0}>Nothing sent or received yet.</p>
      <ul id="history-list" className="list">
        {rows.map(({ id, name, size, direction, result, at }) => (
          <li key={id}>
            <div>
              <strong>{name}</strong>
              <span>{FILTERS[direction]} · {formatBytes(size)} · {at.toLocaleTimeString()}</span>
            </div>
            <span className={`pill ${result}`}>{RESULTS[result]}</span>
          </li>
        ))}
        {before.map(({ id, name, size, direction, who, at }) => (
          <li key={`before-${id}`} className="before">
            <div>
              <strong>{name}</strong>
              <span>{direction === "sent" ? "Sent to" : "Received from"} {who ?? "a link"} · {formatBytes(size)} · {formatDay(new Date(at))}</span>
            </div>
            <span className="pill done">{RESULTS.done}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
