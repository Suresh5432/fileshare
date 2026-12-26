// The system's own notifications, while Sharely is open but not in front. Whether they are
// wanted is kept in this browser only.
const ON = "sharely-notify";
const worker = () => navigator.serviceWorker.register("/l/sw.js");

/// Not on iPhones, for one, unless the page is on the Home Screen.
export const canNotify = () => "Notification" in window && "serviceWorker" in navigator;

export function notifies() {
  try {
    return canNotify() && Notification.permission === "granted" && localStorage.getItem(ON) === "yes";
  } catch {
    return false;
  }
}

/// Turning them on asks the browser, which asks the person.
export async function setNotifies(on) {
  if (on) {
    if (await Notification.requestPermission() !== "granted") {
      throw new Error("Your browser blocks notifications from Sharely. Allow them in its settings for this site, then try again.");
    }
    await worker();
  }
  localStorage.setItem(ON, on ? "yes" : "no");
}

/// Show it, unless the person is looking at the page.
export async function notify(text) {
  if (!notifies() || (!document.hidden && document.hasFocus())) return;
  const registration = await worker();
  await navigator.serviceWorker.ready;
  await registration.showNotification("Sharely", { body: text });
}
