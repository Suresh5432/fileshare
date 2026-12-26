import { useRef, useState } from "react";
import { SearchIcon } from "./Icons.jsx";

/// A round button that unrolls into a search field, and rolls up again when left empty.
export function Search({ label, onSearch, ...rest }) {
  const field = useRef(null);
  const [open, setOpen] = useState(false);
  const close = () => {
    field.current.value = "";
    onSearch("");
    setOpen(false);
  };
  return (
    <div className={`search${open ? " open" : ""}`} role="search" {...rest}>
      <button type="button" className="icon" aria-label={open ? "Close search" : label} aria-expanded={open}
        // Keeps the focus in the field, so leaving it does not close and reopen it.
        onPointerDown={(event) => event.preventDefault()}
        onClick={() => {
          if (open) close();
          else {
            setOpen(true);
            field.current.focus();
          }
        }}><SearchIcon /></button>
      <input ref={field} type="search" aria-label={label} placeholder={label} autoComplete="off" tabIndex={open ? 0 : -1}
        onFocus={() => setOpen(true)} onInput={(event) => onSearch(event.target.value)}
        onBlur={(event) => { if (!event.target.value) close(); }}
        onKeyDown={(event) => { if (event.key === "Escape") { close(); field.current.blur(); } }} />
    </div>
  );
}
