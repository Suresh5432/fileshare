import { useEffect, useRef } from "react";
import { ActionButton } from "../components/ActionButton.jsx";
import { Contacts } from "../components/account/Contacts.jsx";
import { Devices } from "../components/account/Devices.jsx";
import { AccountId, Settings } from "../components/account/Settings.jsx";
import { Inbox } from "../components/account/Inbox.jsx";
import { SendFile } from "../components/account/SendFile.jsx";
import { SignIn } from "../components/account/SignIn.jsx";
import { Tabs } from "../components/account/Tabs.jsx";
import { RecentTransfers, TransferCard } from "../components/account/Transfers.jsx";
import { Welcome } from "../components/account/Welcome.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { Toasts } from "../components/Toasts.jsx";
import { useAccount } from "../hooks/useAccount.js";
import { SayProvider, useMessages } from "../hooks/useMessages.jsx";

export default function Account() {
  const messages = useMessages();
  const { stored, view, transfers, actions } = useAccount(messages.say);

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
          <ActionButton id="forget" hidden={!stored} action={actions.forget}>Forget this device</ActionButton>
        </div>
      </header>

      <main id="app">
        <SignIn hidden={view.open} stored={stored} actions={actions} />
        <Toasts messages={messages} />

        <section id="dashboard" hidden={!view.open}>
          <Tabs shown={view.open} />
          <div className="views">
            <Welcome />
            <TransferCard transfers={transfers} />
            <SendFile view={view} actions={actions} />
            <Inbox view={view} actions={actions} />
            <RecentTransfers transfers={transfers} />
            <Devices view={view} actions={actions} />
            <Contacts contacts={view.contacts} actions={actions} />
            <Settings plan={view.plan} actions={actions} />
            <AccountId id={view.id} />
          </div>
        </section>
      </main>
    </SayProvider>
  );
}
