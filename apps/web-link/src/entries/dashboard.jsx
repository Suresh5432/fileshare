import { mount } from "../mount.jsx";
import { returnFromGoogle } from "../lib/google.js";
import Account from "../pages/Account.jsx";

returnFromGoogle();
mount(<Account />);
