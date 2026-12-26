import { SearchIcon } from "./Icons.jsx";

/// A field that narrows a list while typing. Escape empties it.
export const Search = ({ label, onSearch }) => (
  <label className="search">
    <SearchIcon />
    <input type="search" aria-label={label} placeholder={label} autoComplete="off" onInput={(event) => onSearch(event.target.value)}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.target.value = "";
        onSearch("");
      }} />
  </label>
);
