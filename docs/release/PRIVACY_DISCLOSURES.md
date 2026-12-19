# Privacy disclosures

This document describes the launch data disclosures for the Sharely prototype.

## User content

Selected files are copied to app-private storage for active Android sends and removed
from the temporary copy after sending. Received files are stored in the app-private
`files/received` directory. Share payloads are application-encrypted; the blind server
does not receive plaintext content.

## Device and account information

The Android app persists a local account ID, a local SQLite database, share metadata,
recipient groups and an entitlement cache. A device ID may be generated for local peer
advertising. The account-chain and keystore state must be disclosed accurately once the
production account-key implementation is enabled.

## Network information

LAN discovery uses UDP port 46821 and direct TCP connections. Server endpoints receive
presence, signaling, mailbox metadata and ciphertext according to the selected route.

## Account deletion

Any active device of an account can delete it from the Account tab. The device signs a
one-time challenge, and the server then deletes, at once and for good: the device chain
and devices, sign-in tokens, mailbox shares and share links the account sent, its copies
of shares sent to it (and shares sent to it alone), clipboard items, synced documents,
push registrations and queued notifications, presence and signals, and plan and
subscription records. Database backups keep deleted rows until they expire, so publish
the backup retention period. Contacts, received files and local copies of documents stay
on the user's devices until the app is removed. A subscription bought through Google Play
or the App Store must be cancelled in that store.

## Payments

Store or hosted-checkout providers collect purchase and billing information under their
own terms. Sharely stores provider references and entitlement state, not card details.
The server stores provider customer/subscription references in the billing schema.

## Store disclosures

The release owner must confirm and publish:

- what data is collected;
- what data is shared;
- encryption in transit and at rest;
- account deletion behavior;
- data deletion or export options;
- data retention and expiration;
- third-party SDK and provider names;
- analytics and crash-reporting status.

## Security-sensitive limitations

The Android prototype currently does not use the reviewed Noise radio adapter or
authenticated peer identity for every LAN prototype transfer. The app must not make
stronger security claims than the implementation supports.
