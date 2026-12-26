import { Decoded } from "../Decoded.jsx";
import { ReceiveIcon, SendIcon } from "../Icons.jsx";

const Action = ({ href, tone = "", icon, title, children }) => (
  <a className="action" href={href}>
    <span className={`orb ${tone}`} aria-hidden="true">{icon}</span>
    <span><strong>{title}</strong>{children}</span>
  </a>
);

export function Welcome() {
  return (
    <section className="panel welcome" id="home">
      <p className="eyebrow">Send. Receive. Anywhere.</p>
      <Decoded as="h2">What are you moving today?</Decoded>
      <p>Everything is encrypted in this browser before it leaves.</p>
      <div className="actions">
        <Action href="#send-view" icon={<SendIcon width={2.2} />} title="Send files">To a friend, a group, or anyone with a link</Action>
        <Action href="#receive" tone="cyan" icon={<ReceiveIcon width={2.2} />} title="Receive files">Show a code to scan, or see what was sent to you</Action>
      </div>
    </section>
  );
}
