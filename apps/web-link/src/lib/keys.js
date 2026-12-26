// What this browser keeps, in IndexedDB. The seed is stored encrypted under an AES key
// the browser will not export, so reading the database alone does not reveal it. Script
// on this page still can use it: the page's Content-Security-Policy is what keeps other
// script out.

const request = (operation) =>
  new Promise((resolve, reject) => {
    operation.onsuccess = () => resolve(operation.result);
    operation.onerror = () => reject(operation.error);
  });

async function withKeys(mode, action) {
  const opening = indexedDB.open("sharely-web", 1);
  opening.onupgradeneeded = () => opening.result.createObjectStore("keys");
  const db = await request(opening);
  try {
    const transaction = db.transaction("keys", mode);
    const done = new Promise((resolve, reject) => {
      transaction.oncomplete = resolve;
      transaction.onerror = transaction.onabort = () => reject(transaction.error);
    });
    const result = await action(transaction.objectStore("keys"));
    await done;
    return result;
  } finally {
    db.close();
  }
}

export async function saveSeed(seed) {
  const wrapping = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const sealed = new Uint8Array(await crypto.subtle.encrypt({ name: "AES-GCM", iv }, wrapping, seed));
  await withKeys("readwrite", async (keys) => {
    keys.put(wrapping, "wrapping");
    keys.put({ iv, sealed }, "device");
  });
}

export async function loadSeed() {
  const [wrapping, device] = await withKeys("readonly", (keys) =>
    Promise.all([request(keys.get("wrapping")), request(keys.get("device"))]));
  if (!wrapping || !device) return null;
  try {
    const iv = Uint8Array.from(device.iv);
    const sealed = Uint8Array.from(device.sealed);
    return new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv }, wrapping, sealed));
  } catch {
    return null;
  }
}

// The account this device is in: `{ device, user, chain }`. `chain` holds the
// verified chain entries in hex, and is empty while the device waits for approval.
export const loadAccount = async (device) => {
  const account = await withKeys("readonly", (keys) => request(keys.get("account")));
  return account && (!device || account.device === device) ? account : null;
};
export const saveAccount = (account) => withKeys("readwrite", async (keys) => { keys.put(account, "account"); });

export const forgetSeed = () => withKeys("readwrite", async (keys) => { keys.clear(); });

// --- Contacts ---------------------------------------------------------------------
// Kept in this browser only, for each account, and forgotten with its key.

export const loadContacts = async (user) =>
  (await withKeys("readonly", (keys) => request(keys.get(`contacts-${user}`)))) ?? [];
export const saveContacts = (user, contacts) =>
  withKeys("readwrite", async (keys) => { keys.put(contacts, `contacts-${user}`); });
