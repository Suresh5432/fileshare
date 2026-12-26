import { useSyncExternalStore } from "react";
import { USUAL, chatPrefs, onChatPrefs } from "../lib/chat-prefs.js";

export const useChatPrefs = () => useSyncExternalStore(onChatPrefs, chatPrefs, () => USUAL);
