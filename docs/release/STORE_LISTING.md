# Store listing package

## App identity

- Name: Sharely
- Package/application ID: `dev.sharely.android`
- Category: Productivity / File Sharing
- Version: 1.0.0
- Minimum Android: API 26
- Target Android: API 35

## Short description

Share encrypted files across devices over local networks or supported relay paths.

## Full description

Sharely sends file shares using receiver-driven transfer and application-layer
encryption. The Android app supports local peer discovery, file selection, receiving,
resume-aware transfer state, recipient groups and plan/entitlement information.

LAN prototype transfers are intended for trusted networks. The app must keep the
receiver open until the transfer completes.

## Feature claims

Only public-store claims that have completed device validation may be retained:

- peer discovery on a permitted local network;
- one active LAN transfer at a time;
- app-private received-file storage;
- end-to-end encrypted share payloads;
- saved recipient groups;
- free and paid server-backed entitlement limits.

Do not claim that every LAN or radio environment is supported. Network administrators
must permit UDP discovery and direct TCP connections.

## Required store data

- final application icon;
- Android feature graphic;
- phone screenshots showing send, receive, peer discovery and plan states;
- support URL;
- privacy-policy URL;
- publisher identity;
- app categorization;
- content rating answers;
- export-compliance answer;
- data safety answers.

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
