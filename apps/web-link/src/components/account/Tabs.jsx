import { useCallback, useEffect, useLayoutEffect, useState } from "react";
import { useGlide } from "../../hooks/useGlide.js";
import { DevicesIcon, HomeIcon, NearbyIcon, ReceiveIcon, SendIcon } from "../Icons.jsx";

/// Each has a screen of its own, named by the address after "#".
const TABS = [
  ["home", "Home", HomeIcon],
  ["send-view", "Send", SendIcon],
  ["receive", "Receive", ReceiveIcon],
  ["people", "Friends", DevicesIcon],
];
/// Between Receive and Friends, while connected with someone.
const CONNECTION = ["connection", "Connection", NearbyIcon];
/// These open from the picture at the top.
const OWN = [["profile"], ["settings"]];

/// The screen to show, which follows the address: `[screen, go, detail]`. What follows a
/// "/" in it, as in "#people/…", is the detail: which chat is open.
export function useScreen() {
  const [{ screen, detail }, setScreen] = useState({ screen: "home", detail: null });
  // Before anything is drawn, so that a reload does not show Home first.
  useLayoutEffect(() => {
    const follow = () => {
      const [, name, detail = null] = /^#([^/]*)(?:\/(.*))?$/.exec(location.hash) ?? [];
      const [screen] = [...TABS, CONNECTION, ...OWN].find(([id]) => id === name) ?? TABS[0];
      setScreen({ screen, detail });
    };
    follow();
    window.addEventListener("hashchange", follow);
    return () => window.removeEventListener("hashchange", follow);
  }, []);
  // In braces: newer browsers return a promise, which React would take for a clean-up.
  useEffect(() => { window.scrollTo(0, 0); }, [screen]);
  return [screen, useCallback((to) => { location.hash = to; }, []), detail];
}

/// One screen. The others stay as they were left.
export const Screen = ({ name, screen, children }) => (
  <div className="views" data-screen={name} hidden={name !== screen}>{children}</div>
);

/// `unread` messages are counted on Friends, which goes back to the chat that was left
/// `open` there.
export function Tabs({ screen, unread, open, linked }) {
  const row = useGlide('[aria-current="page"]', `${screen} ${linked}`);
  const tabs = linked ? [...TABS.slice(0, 3), CONNECTION, ...TABS.slice(3)] : TABS;
  return (
    <nav ref={row} className="tabs" aria-label="Account">
      {tabs.map(([id, label, Icon]) => (
        <a key={id} href={`#${id}`} aria-current={screen === id ? "page" : undefined}>
          <Icon />{label}{id === "people" && unread > 0 && <span className="count" aria-label={`${unread} unread`}>{unread > 99 ? "99+" : unread}</span>}
        </a>
      ))}
    </nav>
  );
}
