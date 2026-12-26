import { useCallback, useEffect, useRef, useState } from "react";
import { Contacts } from "../components/account/Contacts.jsx";
import { Devices } from "../components/account/Devices.jsx";
import { AccountId, Settings } from "../components/account/Settings.jsx";
import { Groups } from "../components/account/Groups.jsx";
import { Inbox } from "../components/account/Inbox.jsx";
import { Password } from "../components/account/Password.jsx";
import { SendFile } from "../components/account/SendFile.jsx";
import { SignIn } from "../components/account/SignIn.jsx";
import { Tabs } from "../components/account/Tabs.jsx";
import { RecentTransfers, TransferCard } from "../components/account/Transfers.jsx";
import { Welcome } from "../components/account/Welcome.jsx";
import { ProfileLink } from "../components/Avatar.jsx";
import { HoldButton } from "../components/HoldButton.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { useAccount } from "../hooks/useAccount.js";
import { SayProvider, useMessages } from "../hooks/useMessages.jsx";

export default function Account() {
  const messages = useMessages();
  const { stored, gate, guestLink, view, transfers, actions } = useAccount(messages.say);

  // The password can bring this browser back, so leaving is only signing out.
  const returns = Boolean(view.login?.vault);

  // Who the next file goes to, when chosen from the contacts.
  const [target, setTarget] = useState(null);
  const sendTo = useCallback((key) => {
    setTarget({ key });
    document.getElementById("send-view").scrollIntoView();
  }, []);

  // Once the account is shown, go to the section the address names.
  const wasOpen = useRef(false);
  useEffect(() => {
    if (view.open && !wasOpen.current && /^#[a-z-]+$/.test(location.hash)) {
      document.querySelector(location.hash)?.scrollIntoView();
    }
    wasOpen.current = view.open;
  }, [view.open]);

  return (
    <SayProvider say={messages.say}>
      <header className="topbar">
        <a className="brand" href="/">Sharely</a>
        <h1>Web account</h1>
        <div className="nav-actions">
          <ThemeToggle />
          {view.open && <ProfileLink avatar={view.avatar} name={view.login?.username} />}
          <HoldButton id="forget" hidden={!stored} action={actions.forget} onArm={() => messages.say(returns
            ? "Signing out also removes your contacts from this browser."
            : "This removes the account's key from this browser. Without a password or another device in the account, nothing can open it again.")}>
            {returns ? "Sign out" : "Forget this device"}
          </HoldButton>
        </div>
      </header>

      <main id="app">
        <SignIn hidden={view.open} stored={stored} gate={gate} guest={{ link: guestLink, transfers }} actions={actions} />
        <Toasts messages={messages} />

        <section id="dashboard" hidden={!view.open}>
          <Tabs shown={view.open} />
          <div className="views">
            <Welcome />
            {/* Sharing without an account shows these too, so only one of them is ever there. */}
            {view.open && <TransferCard transfers={transfers} />}
            {view.open && <SendFile view={view} target={target} actions={actions} />}
            <Inbox view={view} actions={actions} />
            <RecentTransfers transfers={transfers} />
            <Contacts contacts={view.contacts} people={view.people} actions={actions} onSendTo={sendTo} />
            <Devices view={view} actions={actions} />
            <Groups view={view} actions={actions} onSendTo={sendTo} />
            <Password login={view.login} actions={actions} />
            <Settings plan={view.plan} actions={actions} />
            <AccountId id={view.id} />
          </div>
        </section>
      </main>
    </SayProvider>
  );
}
