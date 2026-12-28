import { useEffect, useState } from "react";
import { Carousel } from "../components/Carousel.jsx";
import { Decoded } from "../components/Decoded.jsx";
import { DevicesIcon, LinkIcon, NearbyIcon, PauseIcon } from "../components/Icons.jsx";
import { Downloads } from "../components/Downloads.jsx";
import { Magnetic } from "../components/Magnetic.jsx";
import { Scene } from "../components/Scene.jsx";
import { ThemeToggle } from "../components/Theme.jsx";
import { loadAccount, loadSeed } from "../lib/keys.js";
import { supportEmail } from "../lib/site.js";

const STEPS = [
  ["Choose a file", "Open Sharely and drop a file in. Sharing a link needs no account."],
  ["Pick where it goes", "Make an encrypted link, or sign in to send it straight to one of your devices or a contact."],
  ["It arrives", "Scan the link's QR code with a phone, or send the link in a message. It opens in the browser."],
];

const FEATURES = [
  {
    title: "The key stays with you",
    art: <div className="key-link" aria-hidden="true">sharely/l/4f9c…<b>#the-key-stays-here</b></div>,
    text: <>A link's key is the part after the <code>#</code>, which browsers never send to the server. We store only the encrypted form.</>,
  },
  {
    title: "Straight to who is nearby", art: <NearbyIcon />,
    text: "Send shows who else is on your Wi-Fi with Sharely open. Pick them, and the file goes across.",
  },
  {
    title: "Your devices, one account", art: <DevicesIcon />,
    text: "Add a phone or computer by scanning a code, and remove a lost one at any time.",
  },
  {
    title: "Links you control", art: <LinkIcon />,
    text: "A link expires on its own, and you can switch it off whenever you like.",
  },
  {
    title: "Transfers that listen", art: <PauseIcon />,
    text: "See the speed and the time left. Pause, carry on, or cancel and leave nothing behind.",
  },
];

function Hero() {
  return (
    <section className="wrap hero">
      <div>
        <h1>Share anything. <Decoded>Anywhere.</Decoded></h1>
        <p className="lead">
          Your files, seamlessly connected across every device. Each one is encrypted
          before it leaves yours, and only the people you choose can open it.
        </p>
        <div className="hero-actions">
          <Magnetic className="button" href="/l/dashboard#send-view">Share a file</Magnetic>
          <Magnetic className="button ghost" href="#download">Get the app</Magnetic>
        </div>
        <ul className="trust">
          <li>End-to-end encrypted</li>
          <li>No account needed to share a link</li>
          <li>Opens in any browser</li>
        </ul>
      </div>
      <Scene label="An example: a photo on its way to a friend, and a document that has arrived and been saved" />
    </section>
  );
}

/// Whether this browser is a device of an account, so that nobody is asked to sign in twice.
function useMember() {
  const [isMember, setIsMember] = useState(false);
  useEffect(() => {
    const look = () => Promise.all([loadSeed(), loadAccount()])
      .then(([seed, account]) => setIsMember(Boolean(seed && account?.chain.length > 0)))
      .catch(() => {});
    look();
    // Signed in or out in another tab, or before coming back to this page.
    const shown = () => { if (document.visibilityState === "visible") look(); };
    window.addEventListener("pageshow", look);
    document.addEventListener("visibilitychange", shown);
    return () => {
      window.removeEventListener("pageshow", look);
      document.removeEventListener("visibilitychange", shown);
    };
  }, []);
  return isMember;
}

export default function Home() {
  const isMember = useMember();
  const email = supportEmail();
  return (
    <>
      <header className="site-nav">
        <a className="brand" href="/">Sharely</a>
        <div className="nav-actions">
          <ThemeToggle />
          <a className="button ghost" id="account-link" href="/l/dashboard">{isMember ? "My account" : "Sign in"}</a>
        </div>
      </header>

      <main>
        <Hero />

        <section className="wrap section" id="how">
          <div className="panel steps-pane">
            <h2>From this browser to any device</h2>
            <p className="lead">The person receiving needs no app and no account. Their phone, tablet or computer only needs a browser.</p>
            <ol className="flow">
              {STEPS.map(([title, text]) => <li key={title}><h3>{title}</h3><p>{text}</p></li>)}
            </ol>
          </div>
        </section>

        <section className="wrap section">
          <div className="panel section-head">
            <h2>Private by design, simple by default</h2>
            <p className="lead">One place for the files moving between your devices, encrypted from the moment they leave the one they are on.</p>
          </div>
          <Carousel cards={FEATURES} />
        </section>

        <Downloads />

        <section className="wrap section">
          <div className="panel cta">
            <Decoded as="h2">Send your first file now</Decoded>
            <p>No account needed. Anyone with a whole link can open its file, so share it only with the people it is for.</p>
            <Magnetic className="button" href="/l/dashboard#send-view">Open Sharely</Magnetic>
          </div>
        </section>
      </main>

      <footer className="wrap site-footer">
        <span>Sharely · Send. Receive. Anywhere.</span>
        <nav aria-label="Site">
          <a href="/privacy">Privacy policy</a>
          <a href="/support">Support</a>
          <a href="/account/delete">Delete an account</a>
          <a href={`mailto:${email}`}>{email}</a>
        </nav>
      </footer>
    </>
  );
}
