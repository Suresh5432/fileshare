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

## Content and permissions

Explain these permissions in the listing and questionnaire:

- Internet: server, mailbox and transfer connectivity;
- Wi-Fi state and multicast: LAN peer discovery;
- file access: only files selected by the Android document picker;
- storage: app-private received files, not public gallery storage.
