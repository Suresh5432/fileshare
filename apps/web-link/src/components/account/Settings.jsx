import { isPaid, limitsText, planText, usageRows } from "../../lib/plan.js";
import { ActionButton } from "../ActionButton.jsx";
import { Qr } from "../Qr.jsx";
import { ThemeChoice } from "../Theme.jsx";

function Usage({ label, used, limit, text }) {
  const most = Math.max(limit ?? 0, 1);
  return (
    <li>
      {`${label}: ${text}`}
      {limit !== null && <progress max={most} value={Math.min(used, most)} aria-label={label} />}
    </li>
  );
}

export function Settings({ plan, actions }) {
  const paid = Boolean(plan) && isPaid(plan.entitlement);
  // A server without a card provider sells nothing here.
  const sold = Boolean(plan?.sold);
  return (
    <section className="panel half" id="plan-and-storage">
      <h2>Plan and storage</h2>
      <p className="meta">What this account uses.</p>
      <p id="plan">{plan && planText(plan.entitlement)}</p>
      <ActionButton id="upgrade" hidden={paid || !sold} action={actions.upgrade}>Upgrade</ActionButton>
      <ActionButton id="manage" hidden={!paid || !sold} action={actions.manageBilling}>Manage billing</ActionButton>
      <ul id="usage">{plan && usageRows(plan.usage).map((row) => <Usage key={row.label} {...row} />)}</ul>
      <p id="limits" className="note">{plan && limitsText(plan.usage)}</p>
      <h3>Appearance</h3>
      <ThemeChoice />
      <h3>Help and privacy</h3>
      <p className="link-row">
        <a href="/support">Support</a>
        <a href="/privacy">Privacy policy</a>
      </p>
    </section>
  );
}

export function AccountId({ id }) {
  return (
    <section className="panel half">
      <h2>Your account ID</h2>
      <p className="meta">For people who add you as a contact in the app: they scan this.</p>
      <Qr id="account-qr" text={id?.user} label="Your account ID as a QR code" />
      <details id="account-code">
        <summary>Show the code</summary>
        <p id="account">{id && `User ${id.user} · device ${id.device}`}</p>
      </details>
    </section>
  );
}
