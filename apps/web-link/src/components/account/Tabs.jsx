import { useEffect, useState } from "react";
import { useGlide } from "../../hooks/useGlide.js";
import { DevicesIcon, HomeIcon, NearbyIcon, ReceiveIcon, SendIcon, SettingsIcon } from "../Icons.jsx";

const TABS = [
  ["home", "Home", HomeIcon],
  ["send-view", "Send", SendIcon],
  ["receive", "Receive", ReceiveIcon],
  ["people", "Friends", DevicesIcon],
  ["settings", "Settings", SettingsIcon],
];

/// The menu, marking the section in view.
export function Tabs({ shown }) {
  const [current, setCurrent] = useState("home");
  const row = useGlide('[aria-current="true"]', current);
  useEffect(() => {
    if (!shown || typeof IntersectionObserver !== "function") return undefined;
    const inView = new Set();
    const seen = new IntersectionObserver((entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) inView.add(target);
        else inView.delete(target);
      }
      // The lowest row in view, so the last section can be reached. Of two side by side,
      // the one already marked, as when it was just chosen here.
      const lowest = Math.max(...[...inView].map((section) => section.offsetTop));
      const row = TABS.map(([id]) => id)
        .filter((id) => [...inView].some((section) => section.id === id && section.offsetTop === lowest));
      if (row.length > 0) setCurrent((now) => (row.includes(now) ? now : row[0]));
    }, { rootMargin: "-20% 0px -65% 0px" });
    for (const [id] of TABS) seen.observe(document.getElementById(id));
    return () => seen.disconnect();
  }, [shown]);
  return (
    <nav ref={row} className="tabs" aria-label="Account">
      {TABS.map(([id, label, Icon]) => (
        <a key={id} href={`#${id}`} aria-current={current === id ? "true" : undefined} onClick={() => setCurrent(id)}>
          <Icon />{label}
        </a>
      ))}
      <a href="/l/nearby"><NearbyIcon />Nearby</a>
    </nav>
  );
}
