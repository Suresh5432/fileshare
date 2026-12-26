import { useCallback, useEffect, useState } from "react";
import { useGlide } from "../../hooks/useGlide.js";
import { DevicesIcon, HomeIcon, ReceiveIcon, SendIcon } from "../Icons.jsx";

/// Each has a screen of its own, named by the address after "#".
const TABS = [
  ["home", "Home", HomeIcon],
  ["send-view", "Send", SendIcon],
  ["receive", "Receive", ReceiveIcon],
  ["people", "Friends", DevicesIcon],
];
/// These open from the picture at the top.
const OWN = [["profile", "Profile"], ["settings", "Settings"]];

/// The screen to show, which follows the address: `[screen, go]`.
export function useScreen() {
  const [screen, setScreen] = useState("home");
  useEffect(() => {
    const follow = () => {
      const [found] = [...TABS, ...OWN].find(([id]) => `#${id}` === location.hash) ?? TABS[0];
      setScreen(found);
    };
    follow();
    window.addEventListener("hashchange", follow);
    return () => window.removeEventListener("hashchange", follow);
  }, []);
  // In braces: newer browsers return a promise, which React would take for a clean-up.
  useEffect(() => { window.scrollTo(0, 0); }, [screen]);
  return [screen, useCallback((id) => { location.hash = id; }, [])];
}

/// One screen. The others stay as they were left.
export const Screen = ({ name, screen, children }) => (
  <div className="views" data-screen={name} hidden={name !== screen}>{children}</div>
);

/// What leads from the profile to the settings, and back.
export const OwnTabs = ({ screen }) => (
  <nav className="segmented own-tabs" aria-label="Your profile">
    {OWN.map(([id, label]) => <a key={id} href={`#${id}`} aria-current={screen === id ? "page" : undefined}>{label}</a>)}
  </nav>
);

/// `unread` messages are counted on Friends.
export function Tabs({ screen, unread }) {
  const row = useGlide('[aria-current="page"]', screen);
  return (
    <nav ref={row} className="tabs" aria-label="Account">
      {TABS.map(([id, label, Icon]) => (
        <a key={id} href={`#${id}`} aria-current={screen === id ? "page" : undefined}>
          <Icon />{label}{id === "people" && unread > 0 && <span className="count" aria-label={`${unread} unread`}>{unread > 99 ? "99+" : unread}</span>}
        </a>
      ))}
    </nav>
  );
}
