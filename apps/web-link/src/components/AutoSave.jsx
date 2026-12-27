import { useEffect, useState } from "react";
import { autosaves, setAutosave } from "../lib/autosave.js";
import { Toggle } from "./Toggle.jsx";

/// The switch for saving files from known people without asking. `onTurnOn` hears of it.
export function AutoSave({ onTurnOn }) {
  // Read once the page runs: the built HTML knows no visitor.
  const [on, setOn] = useState(false);
  useEffect(() => setOn(autosaves()), []);
  return (
    <div className="form"><Toggle id="autosave" label="Save files automatically" checked={on} onChange={({ target }) => {
      setAutosave(target.checked);
      setOn(target.checked);
      if (target.checked) onTurnOn?.();
    }} note="From your own devices, and from people you added who are nearby, while this page is open. Files from anyone else always ask first." /></div>
  );
}
