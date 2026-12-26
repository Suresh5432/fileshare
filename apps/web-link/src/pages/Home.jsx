import { useEffect, useState } from "react";
import { Carousel } from "../components/Carousel.jsx";
import { Decoded } from "../components/Decoded.jsx";
import { BrowserIcon, DevicesIcon, LinkIcon, LockIcon, NearbyIcon, PauseIcon } from "../components/Icons.jsx";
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
    title: "The key stays with you", tone: "", icon: <LockIcon />,
    text: <>A link's key is the part after the <code>#</code>, which browsers never send to the server. We store only the encrypted form.</>,
  },
  {
    title: "Your devices, one account", tone: "cyan", icon: <DevicesIcon />,
    text: "Add a phone or computer by scanning a code. Each device has its own key, and you can remove a lost one at any time.",
  },
  {
    title: "Straight to who is nearby", tone: "green", icon: <NearbyIcon />,
    text: "Send shows who else is on your Wi-Fi with Sharely open. Pick them, and the file goes from one browser to the other.",
  },
  {
    title: "Links you control", tone: "violet", icon: <LinkIcon />,
    text: "Share a link with anyone. It expires on its own, and you can revoke it from your account whenever you like.",
  },
  {
    title: "Nothing to install", tone: "green", icon: <BrowserIcon />,
    text: "A link opens in the browser that is already there. The file is decrypted on the device that opens it.",
  },
  {
    title: "Transfers that listen", tone: "", icon: <PauseIcon />,
    text: "Watch the speed and the time left. Pause a transfer and pick it up again, or cancel it and nothing is left behind.",
  },
];

function Hero() {
  return (
    <section className="wrap hero">
      <div>
        <p className="eyebrow">Send. Receive. Anywhere.</p>
        <h1>Share anything. <Decoded className="gradient-text">Anywhere.</Decoded></h1>
        <p className="lead">
          Your files, seamlessly connected across every device. Each one is encrypted
          before it leaves yours, and only the people you choose can open it.
        </p>
        <div className="hero-actions">
          <Magnetic className="button" href="/l/dashboard#send-view">Share a file</Magnetic>
          <Magnetic className="button ghost" href="#how">See how it works</Magnetic>
        </div>
        <ul className="trust">
          <li>End-to-end encrypted</li>
          <li>No account needed to share a link</li>
          <li>Opens in any browser</li>
        </ul>
      </div>
      <Scene label="A phone, a tablet, a laptop and a desktop computer connected through a glowing hub, with files moving between them" />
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
          <p className="eyebrow">Three steps</p>
          <h2>From this browser to any device</h2>
          <p className="lead">The person receiving needs no app and no account. Their phone, tablet or computer only needs a browser.</p>
          <ol className="flow">
            {STEPS.map(([title, text]) => (
              <li key={title} className="panel">
                <h3>{title}</h3>
                <p>{text}</p>
              </li>
            ))}
          </ol>
        </section>

        <section className="wrap section">
          <p className="eyebrow">Why Sharely</p>
          <h2>Private by design, simple by default</h2>
          <p className="lead">One place for the files moving between your devices, encrypted from the moment they leave the one they are on.</p>
          <Carousel cards={FEATURES} />
        </section>

        <section className="wrap section">
          <div className="cta">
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
