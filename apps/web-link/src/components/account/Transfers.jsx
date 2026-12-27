import { useState, useSyncExternalStore } from "react";
import { badge } from "../../lib/format.js";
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

export function RecentTransfers({ transfers, kept }) {
  const { history } = useTransfers(transfers);
  const [filter, setFilter] = useState("all");
  const rows = history.filter(({ direction }) => filter === "all" || direction === filter);
  return (
    <section className="panel" id="history">
      <div className="panel-head">
        <div>
          <h2>Recent transfers</h2>
          <p className="meta">Since you opened this page. {kept ? <>Everything before is under <a href="/l/dashboard#send-view">Send</a> and <a href="/l/dashboard#receive">Receive</a> in your account.</> : "The list is not saved, so no file names are left behind."}</p>
        </div>
        <Segmented label="Show" choices={FILTERS} value={filter} onChoose={setFilter} />
      </div>
      <p id="history-empty" className="empty" hidden={rows.length > 0}>Nothing sent or received yet.</p>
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
      </ul>
    </section>
  );
}
