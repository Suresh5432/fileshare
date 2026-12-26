import { useCallback, useState, useSyncExternalStore } from "react";
import { Friends } from "../components/account/Friends.jsx";
import { Devices } from "../components/account/Devices.jsx";
import { AccountId, Settings } from "../components/account/Settings.jsx";
import { Inbox, SharedLinks } from "../components/account/Inbox.jsx";
import { Profile } from "../components/account/Profile.jsx";
import { Password } from "../components/account/Password.jsx";
import { SendFile } from "../components/account/SendFile.jsx";
import { SignIn } from "../components/account/SignIn.jsx";
import { ReceiveNearby } from "../components/account/ReceiveNearby.jsx";
import { OwnTabs, Screen, Tabs, useScreen } from "../components/account/Tabs.jsx";
import { RecentTransfers, TransferCard } from "../components/account/Transfers.jsx";
import { Welcome } from "../components/account/Welcome.jsx";
import { Met, Offers } from "../components/Offers.jsx";
import { ProfileLink } from "../components/Avatar.jsx";
import { Notifications } from "../components/Notifications.jsx";
import { HoldButton } from "../components/HoldButton.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { useRadar } from "../hooks/useRadar.js";
import { useAccount } from "../hooks/useAccount.js";
import { SayProvider, useMessages } from "../hooks/useMessages.jsx";

/// Files offered by people nearby, on whichever screen is shown.
function People({ nearby }) {
  const { offers, met } = useSyncExternalStore(nearby.subscribe, nearby.getState, nearby.getState);
  return <><Offers offers={offers} nearby={nearby} /><Met met={met} nearby={nearby} /></>;
}

export default function Account() {
  const messages = useMessages();
  const { stored, gate, guestLink, view, transfers, nearby, actions } = useAccount(messages.say);

  // The password can bring this browser back, so leaving is only signing out.
  const returns = Boolean(view.login?.vault);

  const [screen, go] = useScreen();
  const radar = useRadar(nearby, view.open && (screen === "send-view" || screen === "receive"));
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
        <a className="brand" href="/">Sharely</a>
        <h1>Web account</h1>
        <div className="nav-actions">
          <Notifications messages={messages} transfers={transfers} />
          <ThemeToggle />
          {view.open && <ProfileLink avatar={view.avatar} name={view.login?.username} />}
          <HoldButton id="forget" hidden={!stored} action={actions.forget} onArm={() => messages.say(returns
            ? "Signing out also removes your contacts from this browser."
            : "This removes the account's key from this browser. Without a password or another device in the account, nothing can open it again.", false, "passing")}>
            {returns ? "Sign out" : "Forget this device"}
          </HoldButton>
        </div>
      </header>

      <main id="app">
        <SignIn hidden={view.open} stored={stored} gate={gate} guest={{ link: guestLink, transfers }} actions={actions} />
        <Toasts messages={messages} />

        <section id="dashboard" hidden={!view.open}>
          <Tabs screen={screen} unread={unread} />
          <div className="screens" data-screen={screen}>
            <div className="views always">
              {/* Sharing without an account shows it too, so only one of them is ever there. */}
              {view.open && <TransferCard transfers={transfers} />}
              {view.open && <People nearby={nearby} />}
            </div>
            <Screen name="home" screen={screen}>
              <Welcome />
              <RecentTransfers transfers={transfers} />
            </Screen>
            <Screen name="send-view" screen={screen}>
              {view.open && <SendFile view={view} radar={radar} target={target} actions={actions} />}
              <SharedLinks view={view} actions={actions} />
            </Screen>
            <Screen name="receive" screen={screen}>
              <ReceiveNearby radar={radar} avatar={view.avatar} open={view.open && screen === "receive"} />
              <Inbox view={view} actions={actions} />
            </Screen>
            <Screen name="people" screen={screen}>
              <Friends view={view} active={screen === "people"} actions={actions} onSendTo={sendTo} />
            </Screen>
            <Screen name="profile" screen={screen}>
              <OwnTabs screen={screen} />
              {view.open && <Profile say={messages.say} open={screen === "profile"} getSession={actions.getSession} onPicture={actions.showPicture} />}
            </Screen>
            <Screen name="settings" screen={screen}>
              <OwnTabs screen={screen} />
              <Settings plan={view.plan} actions={actions} />
              <Password login={view.login} actions={actions} />
              <Devices view={view} actions={actions} />
              <AccountId id={view.id} />
            </Screen>
          </div>
        </section>
      </main>
    </SayProvider>
  );
}
