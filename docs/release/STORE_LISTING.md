# Store listing package

## App identity

- Name: Sharely
- Package/application ID: `dev.sharely.android`. It cannot change after the first
  upload, so confirm it first.
- Category: Productivity
- Version: set by the signed-release workflow
- Minimum Android: API 26
- Target Android: API 35. Google Play raises the minimum every year: check it before
  submitting.

## Short description

Send encrypted files, notes and clipboard between your devices and contacts.

(76 of 80 characters.)

## Full description

```text
Sharely moves files between your own devices and to people you trust. Files are encrypted on your device, and only the devices you send to can open them.

NEARBY
• Send to a device on the same network, without using the server.
• By default Sharely accepts files only from your own devices and your contacts.
• An interrupted transfer continues from where it stopped.

WHEN THEY ARE NOT NEARBY
• Send to your other devices, a contact or a group. The file waits, encrypted, until they receive it.
• Make a share link that opens in a browser. The key is in the link itself, so share it only with people who should open the file.

YOUR DEVICES TOGETHER
• Notes and folders that stay in sync on all your devices.
• Send your clipboard to your other devices while Sharely is open.
• Add a device or a contact with a QR code, and remove a device at any time.

PRIVATE BY DESIGN
• No email address or phone number is needed for an account.
• Your device keys are protected by Android Keystore.
• No ads and no analytics. Crash reports are off unless you turn them on.
• Delete your account in the app at any time.

FREE PLAN
• Nearby transfers have no size limit set by Sharely.
• Through the server: files up to 2 GB, 5 GB waiting at a time, up to 10 recipients each, kept for 7 days, and 3 active share links.
• Up to 5 devices.

GOOD TO KNOW
• Nearby transfers need both devices on a network that lets them reach each other. Some guest and office networks do not.
• Everything other than nearby transfers needs a Sharely server connection.
```

(1535 of 4,000 characters.)

## Feature claims

Everything in the description exists in the app, but nothing has run on a physical
phone yet. Before publishing, check each claim in the device matrix
(`DEVICE_MATRIX.md`) and remove any that fails. The plan limits must match the
server's free plan.

Do not add claims of a security audit or certification: the external cryptographic
review is still open (`LAUNCH_AUDIT.md`). Do not claim that every network works.

## Required store data

| Item | State |
|---|---|
| Icon, 512 × 512 | `store-assets/icon.png` |
| Feature graphic, 1024 × 500 | `store-assets/feature-graphic.png` |
| Phone screenshots (2 to 8) | To take on a phone: Nearby, Inbox, Links, Folders, Account |
| Support URL and email, privacy-policy URL | `https://sharely.shop/support`, `support@sharely.shop` (forwarded to the owner's inbox), `https://sharely.shop/privacy` |
| Account-deletion URL | `https://<server>/account/delete`, once deployed |
| Publisher identity | Needs the Play Console account |
| Content rating | Draft answers below |
| Data safety | Draft answers below |
| Export compliance | The app uses standard published encryption; the publisher answers |

The PNGs are drawn from the SVG next to each, in the launcher icon's shapes and colours.

### Content rating (draft)

- App type: utility, productivity, communication or other. Not a game.
- Violence, sexual content, language, controlled substances, gambling: none in the app.
- Users can exchange content: yes, files, messages, stickers and pictures of their own with
  friends, groups, devices and contacts they accept. They can block someone. There is no
  public feed; someone is found only by exact name or address, and public groups only by
  friends of their admin.
- Shares the user's location: no.
- Digital purchases: only if paid plans are turned on.

### Data safety (draft)

The publisher is responsible for these answers. Check them against Google's current
definitions and the build being released.

| Data | Collected | Why | Notes |
|---|---|---|---|
| Files, notes, clipboard | No, if Google's exception for end-to-end encrypted data applies | App functionality | The server holds only ciphertext. Check the exception before release: for web accounts with a confirmed email address the operator holds a key that could open it (ADR 0013), so "Yes" may be the right answer |
| User IDs | Yes, required | Account management | Random account id, and a username if one was set |
| Email address | Yes, optional | Account management | Only for accounts given a password; used to sign in and to send codes |
| Device or other IDs | Yes, required | App functionality | Device ids and public keys |
| Crash logs | Yes, optional | Diagnostics | Off by default, kept 30 days; see below |
| Purchase history | Only with paid plans | Account management | Verified with Google Play |
| Contacts | Yes, optional | App functionality (finding friends) | Only after the user presses "Find friends from contacts" and allows it: the email addresses in the address book go to Sharely's server, which compares them and keeps none. Google asks for a prominent explanation before the permission; the app shows it next to the button |
| Messages | No, if the same exception applies | App functionality | Chat messages are end-to-end encrypted, with the same caution as for files |
| App activity | Yes, for accounts | App functionality | For the profile: direction, size, time and duration of each transfer, no names. The user can clear it |

- Data is encrypted in transit: yes.
- Users can ask for deletion: yes, in the app and at the account-deletion URL.
- Data shared with third parties: none, apart from service providers.

## Data safety and crash reporting

In the Play Data Safety form, list app crash reports as optional, collected only
after the user enables Settings → Crash reporting. The data is the exception type,
code stack frames, app version, crash time, and the account and device IDs; it goes
only to Sharely's own server, is retained for 30 days from receipt, and is deleted
with the account. No third-party crash-reporting SDK is included, and reports never
contain file contents, encryption keys, message text, contacts or chunks. Show the
same explanation in the Settings switch so the choice is disclosed in the app.

## Data safety and push

If the release is built with push (`SHARELY_FCM_*`), also list "Device or other IDs":
the Firebase installation token, collected for app functionality, sent to Sharely's
server and handled by Google as a service provider. The user can turn it off in
Settings → Wake-ups. No analytics SDK is included.

## Content and permissions

Explain these permissions in the listing and questionnaire:

- Internet: server, mailbox and transfer connectivity;
- Wi-Fi state and multicast: LAN peer discovery;
- file access: only files selected by the Android document picker;
- storage: app-private received files, not public gallery storage.
