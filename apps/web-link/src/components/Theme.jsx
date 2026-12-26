import { useSyncExternalStore } from "react";
import { changeTheme, getTheme, isDark, subscribeTheme } from "../lib/theme.js";
import { ThemeIcon } from "./Icons.jsx";
import { Segmented } from "./Segmented.jsx";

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
  return <Segmented label="Theme" choices={CHOICES} value={theme} onChoose={(value, event) => changeTheme(value, event.currentTarget)} />;
}
