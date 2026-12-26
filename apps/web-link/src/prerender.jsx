import { renderToString } from "react-dom/server";
import Home from "./pages/Home.jsx";
import Account from "./pages/Account.jsx";
import LinkDownload from "./pages/LinkDownload.jsx";
import Privacy from "./pages/Privacy.jsx";
import Support from "./pages/Support.jsx";
import DeleteAccount from "./pages/DeleteAccount.jsx";

const PAGES = { home: Home, dashboard: Account, index: LinkDownload, privacy: Privacy, support: Support, "delete": DeleteAccount };

export const pages = Object.keys(PAGES);

export function render(name) {
  const Page = PAGES[name];
  return renderToString(<Page />);
}
