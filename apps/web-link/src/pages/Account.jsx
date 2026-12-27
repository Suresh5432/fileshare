import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { Friends } from "../components/account/Friends.jsx";
import { Devices } from "../components/account/Devices.jsx";
import { AccountId, Settings } from "../components/account/Settings.jsx";
import { Inbox } from "../components/account/Inbox.jsx";
import { OpenLink } from "../components/account/OpenLink.jsx";
import { SharedLinks } from "../components/account/SharedLinks.jsx";
import { Profile } from "../components/account/Profile.jsx";
import { Password } from "../components/account/Password.jsx";
import { SendFile } from "../components/account/SendFile.jsx";
import { SignIn } from "../components/account/SignIn.jsx";
import { ReceiveNearby } from "../components/account/ReceiveNearby.jsx";
import { NotificationSettings } from "../components/account/NotificationSettings.jsx";
import { Screen, Tabs, useScreen } from "../components/account/Tabs.jsx";
import { FileHistory } from "../components/account/FileHistory.jsx";
import { RecentTransfers, TransferCard } from "../components/account/Transfers.jsx";
import { Welcome } from "../components/account/Welcome.jsx";
import { Connection, ConnectPopup } from "../components/Connection.jsx";
import { Met, Offers } from "../components/Offers.jsx";
import { ProfileLink } from "../components/Avatar.jsx";
import { Notifications } from "../components/Notifications.jsx";
import { HoldButton } from "../components/HoldButton.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { hasChat } from "../lib/chat.js";
import { keptTop, settled } from "../lib/opening.js";
import { askOnce, followNotifications } from "../lib/notify.js";
import { useOnline } from "../hooks/useOnline.js";
import { useKeptNotes } from "../hooks/useKeptNotes.js";
import { useRadar } from "../hooks/useRadar.js";
import { useAccount } from "../hooks/useAccount.js";
import { SayProvider, useMessages } from "../hooks/useMessages.jsx";

/// Where the account is about to appear. Only shown while `start.js` says so.
const Opening = () => (
  <div className="opening" aria-hidden="true">
    <div className="tabs">{[0, 1, 2, 3].map((one) => <i key={one} />)}</div>
    <section className="panel connection space" />
    <div className="opening-panels"><section className="panel"><i /><i /><i /></section><section className="panel"><i /><i /></section></div>
  </div>
);

/// Files offered by people nearby, on whichever screen is shown.
function People({ nearby, connection }) {
  const { offers, met, peers } = useSyncExternalStore(nearby.subscribe, nearby.getState, nearby.getFirst);
  return <><ConnectPopup peers={peers} nearby={nearby} /><Offers offers={offers} nearby={nearby} />{!connection && <Met met={met} nearby={nearby} />}</>;
}

export default function Account() {
  const messages = useMessages();
  const { stored, gate, guestLink, view, transfers, nearby, actions } = useAccount(messages.say);

  // While a browser that is signed in opens its account, the welcome page stays away.
  const asked = stored === null || Boolean(stored?.waiting || gate.problem || gate.full);
  // The password can bring this browser back, so leaving is only signing out.
  const vault = Boolean(view.login?.vault);
  const username = view.login?.username;
  const { avatar } = view;
  useLayoutEffect(() => { if (view.open || asked) settled(view.open, { avatar, username, returns: vault }); }, [view.open, asked, avatar, username, vault]);
  // The top bar stays as it was during a reload.
  const [before, setBefore] = useState(null);
  useLayoutEffect(() => setBefore(keptTop()), []);
  const kept = view.open || asked ? null : before;
  const top = kept ?? { avatar, username, returns: vault };
  const { returns } = top;

  const [screen, go, detail] = useScreen();
  const { say } = messages;
  const openNote = useCallback(({ to, peer }) => {
    // One about someone who wants to connect accepts that.
    const asker = peer && nearby.getState().peers.find(({ id }) => id === peer);
    if (asker?.link === "asks") nearby.connect(asker).catch((error) => say(error.message, true));
    else if (to === "connection" && !nearby.getState().peers.some(({ link }) => link === "connected" || link === "asks")) {
      say("That connection has ended. Press them on the radar to connect again.", false, "passing");
      go("receive");
    } else go(to);
    window.dispatchEvent(new Event("sharely-open"));
  }, [go, nearby, say]);
  useEffect(() => followNotifications((to) => openNote({ to })), [openNote]);
  // Notifications are on from the start, but the browser wants to be asked, on a click.
  useEffect(() => {
    if (!view.open) return undefined;
    const ask = () => { askOnce().catch(() => {}); };
    document.addEventListener("click", ask, { once: true });
    return () => document.removeEventListener("click", ask);
  }, [view.open]);
  useOnline(view.open, actions.sayHere);
  useKeptNotes(messages, view.open, actions.getSession);
  // The open chat follows the address, so going back leaves it.
  const openKey = view.chat?.key;
  const wanted = screen === "people" && detail && hasChat(view, detail) ? detail : null;
  useEffect(() => {
    if (!view.open || screen !== "people") return;
    if (!wanted) {
      if (openKey) actions.closeChat();
    } else if (wanted !== openKey) actions.openChat(wanted).catch((error) => say(error.message, true));
  }, [view.open, screen, wanted, openKey, actions, say]);
  const openChat = useCallback((key) => go(key ? `people/${key}` : "people"), [go]);

  const radar = useRadar(nearby, view.open, ["send-view", "receive", "connection"].includes(screen), screen === "send-view");
  // The connection has a page of its own, for as long as there is one.
  const { linked, returning } = radar;
  // After a reload the screen stays the one it was.
  const wasAway = useRef(false);
  useEffect(() => { if (returning) wasAway.current = true; }, [returning]);
  useEffect(() => {
    if (linked && !wasAway.current) go("connection");
    if (linked) wasAway.current = false;
  }, [linked, go]);
  useEffect(() => { if (!linked && !returning && screen === "connection") go("receive"); }, [linked, returning, screen, go]);
  // It has the screen to itself, without the menu.
  const alone = (linked || returning) && screen === "connection";
  // Drawn from memory until the account is open.
  const reopening = alone && !view.open && !asked;
  const [shareFiles, setShareFiles] = useState([]);
  const toConnection = useCallback((file, open = true) => {
    if (file) setShareFiles([file]);
    if (open) go("connection");
  }, [go]);
  const unread = Object.values(view.chats).reduce((sum, one) => sum + one.unread, 0);
  // Who the next file goes to, when chosen from the contacts.
  const [target, setTarget] = useState(null);
  const sendTo = useCallback((key) => {
    setTarget({ key });
    go("send-view");
  }, [go]);

  return (
    <SayProvider say={messages.say}>
      <header className="topbar">
        {/* Leaving the page would end a connection. */}
        <a className="brand" href={linked || returning ? "#home" : "/"}>Sharely</a>
        <h1>Web account</h1>
        <div className="nav-actions">
          <Notifications messages={messages} transfers={transfers} onOpen={openNote} />
          <ThemeToggle />
          {(view.open || kept) && <ProfileLink avatar={top.avatar} name={top.username} />}
          <span className={kept ? "slot kept" : "slot"} inert={Boolean(kept)}>
          <HoldButton id="forget" hidden={!stored && !kept} action={actions.forget} onArm={() => messages.say(returns
            ? "Signing out also removes your contacts from this browser."
            : "This removes the account's key from this browser. Without a password or another device in the account, nothing can open it again.", false, "passing")}>
            {returns ? "Sign out" : "Forget this device"}
          </HoldButton>
          </span>
        </div>
      </header>

      <main id="app">
        <SignIn hidden={view.open} stored={stored} gate={gate} guest={{ link: guestLink, transfers }} actions={actions} />
        <Toasts messages={messages} onOpen={openNote} />
        {!reopening && <Opening />}

        <section id="dashboard" className={alone ? "alone" : undefined} hidden={!view.open && !reopening}>
          {!alone && <Tabs screen={screen} unread={unread} open={openKey} linked={linked} />}
          <div className="screens" data-screen={screen}>
            <div className="views always">
              {/* Sharing without an account shows it too, so only one of them is ever there. */}
              {view.open && !alone && <TransferCard transfers={transfers} />}
              {view.open && <People nearby={nearby} connection={alone} />}
            </div>
            <Screen name="home" screen={screen}>
              <Welcome />
              <RecentTransfers transfers={transfers} kept files={view.files} onShow={view.open ? actions.showFiles : undefined} />
            </Screen>
            <Screen name="send-view" screen={screen}>
              {view.open && <SendFile view={view} radar={radar} nearby={nearby} target={target} actions={actions} onConnection={toConnection} />}
              <SharedLinks view={view} shown={screen === "send-view"} actions={actions} />
              <FileHistory view={view} direction="sent" shown={screen === "send-view"} actions={actions} />
            </Screen>
            <Screen name="receive" screen={screen}>
              <ReceiveNearby radar={radar} nearby={nearby} avatar={view.avatar} open={view.open && screen === "receive"} onConnection={toConnection} />
              <OpenLink actions={actions} />
              <Inbox view={view} actions={actions} />
              <FileHistory view={view} direction="received" shown={screen === "receive"} actions={actions} />
            </Screen>
            {(linked || returning) && (
              <Screen name="connection" screen={screen}>
                <Connection state={radar} avatar={view.avatar} nearby={nearby} files={shareFiles} setFiles={setShareFiles} onBack={() => go("home")} />
              </Screen>
            )}
            <Screen name="people" screen={screen}>
              <Friends view={view} active={screen === "people"} actions={actions} onOpen={openChat} onSendTo={sendTo} />
            </Screen>
            {view.open && (
              <Profile say={messages.say} screen={screen} getSession={actions.getSession} onPicture={actions.showPicture}>
                <Password login={view.login} findable={view.findable} actions={actions} />
                <NotificationSettings />
                <Settings plan={view.plan} actions={actions} />
                <Devices view={view} actions={actions} />
                <AccountId id={view.id} />
              </Profile>
            )}
          </div>
        </section>
      </main>
    </SayProvider>
  );
}
