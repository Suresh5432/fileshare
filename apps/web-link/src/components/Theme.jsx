import { useSyncExternalStore } from "react";
import { changeTheme, getTheme, isDark, subscribeTheme } from "../lib/theme.js";
import { ThemeIcon } from "./Icons.jsx";

export function ThemeToggle() {
  return (
    <button className="icon-button" type="button" aria-label="Switch between light and dark"
      onClick={(event) => changeTheme(isDark() ? "light" : "dark", event.currentTarget)}>
      <ThemeIcon />
    </button>
  );
}

const CHOICES = { system: "System", light: "Light", dark: "Dark" };

export function ThemeChoice() {
  const theme = useSyncExternalStore(subscribeTheme, getTheme, () => "system");
  return (
    <div className="segmented" role="group" aria-label="Theme">
      {Object.entries(CHOICES).map(([value, label]) => (
        <button key={value} type="button" aria-pressed={theme === value}
          onClick={(event) => changeTheme(value, event.currentTarget)}>{label}</button>
      ))}
    </div>
  );
}
