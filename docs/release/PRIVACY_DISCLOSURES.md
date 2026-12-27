# Privacy disclosures

This document describes the launch data disclosures for the Sharely prototype.

## User content

Selected files are copied to app-private storage for active Android sends and removed
from the temporary copy after sending. Received files are stored in the app-private
`files/received` directory, and a copy is saved for the user: in Downloads, in the
folder Sharely, on Android 10 and later, and in the Files app, under On My iPhone,
Sharely, on iPhone. Share payloads are application-encrypted; the blind server
does not receive plaintext content.

If Android directory sync is enabled, Sharely retains read access to the folder chosen
through the system picker and periodically reads new or changed files for upload to
the selected synced folder. Stopping directory sync releases that access. Removing a
source file does not delete its synced copy.

## Device and account information

The Android app persists a local account ID, a local SQLite database, share metadata,
recipient groups and an entitlement cache. A device ID may be generated for local peer
advertising. The device's private keys are stored only sealed, under a key held in
Android Keystore (StrongBox where available) or the iOS Keychain. That key is
device-bound and excluded from backups and cloud sync.

An account made with a password, on the web or in an app, has an email address, a username
and a password; one made without can be given them later. The server stores the address, the
username, a hash that checks the password, and a device key sealed so that the
password opens it. The password is not sent. For a confirmed email address the server also
stores what the password opens, sealed under a key that only the operator has, so that an
emailed code can set a new password (ADR 0013). The operator could therefore technically
open such an account. An email service delivers the codes and sees the address and the
code. Deleting the account deletes all of this.

## Network information

LAN discovery uses UDP port 46821 and direct TCP connections. While a device waits to
receive, it answers searches with a random session id and a signature over the
searcher's challenge. Only someone who already has the device's public key (its own
account's devices and people it shared its key or account ID with) can tell who it
is; for everyone else the answer names no device. Server endpoints receive
presence, signaling, mailbox metadata and ciphertext according to the selected route.

## Push wake-ups (Android)

In a build with push configured, the Android app registers a Firebase Cloud Messaging
token with Sharely's server once the device has an account. "Wake-ups" in Settings turns
this off, which removes the token from the server and from Google. When a file, a direct
send, a clipboard item or a note or folder change is waiting, the server sends that token
a message through Google with the kind of item and its random id or number: no file name, sender,
size or content. Google therefore handles an installation token and learns when the
device has something waiting. The names shown in notifications are fetched from
Sharely's server and decrypted on the device. Firebase Analytics is not included, and
message delivery data is not exported.

## Direct internet transfers

A direct send goes from device to device and is not stored on a server. The devices meet
through Sharely's server, which holds the receiving device's network addresses only
while it waits. Until Sharely runs its own relay, the app uses the public relays and
address lookup of n0 (the makers of Iroh): they see both devices' IP addresses and
endpoint keys and how much data passes, not the content. The other device also learns
this device's IP address. A direct send has to be accepted first; only the desktop app,
once told to receive by itself, accepts them from the user's own devices without asking.

## People and groups

The server stores who asked whom to connect and whether they accepted, and each group's
name, owner and members, until they are removed or the account is deleted. The other person
sees the username, never the email address. It cannot read the files sent (ADR 0015).

Two apps that exchange a file nearby tell each other a name: the account's username, or the
device's name without an account. An app that waits for files from anyone also tells that
name to every device on the same network that looks for receivers; one that takes files
only from known people does not. To check a name, and to offer the sender as a friend, the
app asks the server whose device it met, by the device's ID (`POST /v1/people/devices`). The
server answers with the username and picture, not for a blocked account, and keeps nothing
of the question. The app keeps the answers on the device.

Someone can look for friends among contacts they pick on their phone or open from a file. The
browser reads them and sends only their email addresses and phone numbers, which are looked up
and not stored or logged. An account can switch off being found by its address.

The phone apps ask for access to the address book, only when the user presses "Find friends
from contacts". Once allowed, they send the email addresses in it (at most 1000, no names or
numbers) to Sharely's server, again at most once a day while the People tab is used. The
server compares them and does not store or log them. The matches are kept on the phone.
Withdrawing the permission in the system's settings ends this.

The phone apps ask to see the phone's photos, videos and (Android) music, only when the user
opens such a list to choose what to send. The list is read and shown on the phone; only the
files the user sends leave it, encrypted. Without the permission the user can still choose
files with the system's own picker. Google Play asks for a declaration why the app needs
`READ_MEDIA_IMAGES` and `READ_MEDIA_VIDEO` (choosing files to share is its main purpose).

The web page keeps the names and keys of the links it made in that browser, sealed with a key
only it has, so that they can be copied again. The server gets neither, and signing out
removes them.

The web page opens the camera only to scan a QR code, after the browser asks. The pictures
are read in the page, are not kept and go nowhere.

If someone connects Google Contacts, the server reads the names, email addresses and phone
numbers there once, hands them to the page, ends its access and keeps none of them.

The server keeps whom an account blocked, until it unblocks them or is deleted, and does not
tell them.

A public group's name, its owner's username and the number of members are shown to the
owner's friends, who can join; members see each other's usernames. The server also
keeps whom the owner took out, until the group ends or the account is deleted.

## Chat

The server stores each message encrypted, with its sender, the friend or group it is for,
the time, and how far each person has read. The others in the chat are shown how far, unless
the person switches that off in the settings. It also keeps when the
account was last online, shown to friends unless switched off. It cannot read messages. They are deleted after
90 days, when the friendship or group ends, or with the account. Two friends who both have
their chat open connect directly and learn each other's network address; the sealed signals
for that are gone after a minute. If `SHARELY_STUN_URLS` is set, those servers see their
addresses too. Notifications of the system need the browser's permission, can be switched off in the settings, and are made by the
browser itself: no push service is involved (ADR 0017). In the apps the notifications are
made on the device, and its own settings switch them off. Whether they show what was
written is a chat setting. The apps do not connect friends directly.

## Profile

The server stores the number of the picture an account chose, and for each file sent or
received in the web pages or the apps its direction, size, time and duration: no file name, and nobody
else involved. The newest 500 are kept, and totals, until the user clears them or deletes
the account. Friends, group members and people nearby see the picture (ADR 0016). The names of
the files, and whom each went to or came from, are kept in that browser only, encrypted: the newest
300, until the user clears them or signs out.

## Nearby on the web

While the Nearby page or the account's Send or Receive screen is open, or it is connected with someone, the server lists the browser: a made-up name, or for someone
signed in their username, which others on the same network can see, the kind
of browser, a public key, and hashes of its network address or room code under a key
only the server has. For someone signed in it also holds their account and device id and the
device ids of their contacts. Rows expire after 45 seconds without contact and are removed
by the next cleanup, within minutes. Messages between browsers are sealed. Files go
directly between the browsers, which then learn each other's network address, or by a
one-download link that is deleted afterwards. If `SHARELY_STUN_URLS` is set, those servers
see visitors' addresses too (ADR 0014).

## Crash reporting (optional)

Crash reporting is off by default on Android. The switch in Settings must be turned
on before anything is stored or sent. When the app crashes with the switch on, it
writes a bounded report to app-private storage: the exception class name and code
stack frames only, the app version, and when the crash happened. These pending
reports stay on the device. On a later launch, Sharely sends them only if the device
has both an account and a server configured; otherwise they stay pending. Changing
the switch deletes the reports that were not sent.

On iOS, also off by default, the system itself records the crash and gives it to the app
at the next launch (MetricKit). The app sends the exception and signal numbers, the
crashed thread's code positions, the app version and the reporting period's end, and
leaves out the system's descriptive texts.

In the desktop app, also off by default, a failure inside the app is kept in the app's
data folder: the position in Sharely's code where it happened, the names of the
functions that were running, the app version and the time. The failure's own text is
left out, since it could quote a file name. At most 8 reports are kept; they are sent
when the app runs with an account and a server, and changing the switch deletes those
not sent.

Reports go to Sharely's own server at `POST /v1/crash-reports`, authenticated by the
device's bearer token, never to a third-party crash service. The server associates
each report with the account and device IDs and the time it was received, keeps it
for 30 days from receipt, and then deletes it. Deleting the account deletes its
reports as well. Report contents are never written to server logs. Sharely never
includes file contents, encryption keys, message text, contacts, chunks or other
user files in a crash report.

## Push wake-ups on iOS

On by default, with a switch in Settings. The app registers a token with Apple's push
service and gives it to Sharely's server. A push carries only what kind of thing is
waiting and a random ID or sequence number; the app fetches the rest itself. Turning the
switch off unregisters the token with both.

## Account deletion

Any active device of an account can delete it from the Account tab. The device signs a
one-time challenge, and the server then deletes, at once and for good: the device chain
and devices, sign-in tokens, mailbox shares and share links the account sent, its copies
of shares sent to it (and shares sent to it alone), clipboard items, synced documents,
push registrations and queued notifications, presence and signals, crash reports,
and plan and subscription records. Database backups keep deleted rows until they expire, so publish
the backup retention period. Contacts, received files and local copies of documents stay
on the user's devices until the app is removed. A subscription bought through Google Play
or the App Store must be cancelled in that store.

## Camera and QR scanning

Pairing a device and adding a contact can use QR codes. On Android the scanner is
part of the app: it asks for the camera permission (`CAMERA`) when it is first opened,
reads the code on the phone (CameraX and ZXing) and keeps or sends no pictures. On iOS
the app uses the camera through VisionKit on the device (`NSCameraUsageDescription`)
and keeps no images.

## Payments

Paid plans are sold through Google Play, the App Store and Stripe (card checkout for web
and desktop), which collect purchase and billing information, including any email and
card details, under their own terms. Sharely never sees card details. The server stores,
per account: the provider's customer, subscription or transaction references, product,
state and period dates, and the provider events it received (kept as evidence). Stripe
receives the account id as a reference; Google Play and the App Store receive only an
opaque token derived from it. Deleting the account deletes these records and cancels a
Stripe subscription; store subscriptions must be cancelled in the store.

## Store disclosures

The release owner must confirm and publish:

- what data is collected;
- what data is shared;
- encryption in transit and at rest;
- account deletion behavior;
- data deletion or export options;
- data retention and expiration;
- third-party SDK and provider names, including Firebase Cloud Messaging and n0's relays;
- analytics and crash-reporting status. Crash reporting is optional and off by
  default: with opt-in it sends the exception type, code frames, app version, crash
  time and account/device IDs to Sharely's server, retained 30 days, with no
  third-party crash SDK.

## Security-sensitive limitations

The apps do not yet use the reviewed Noise radio adapter for LAN transfers. Nearby
transfers check the other device's identity against the user's own devices and
contacts by default; a transfer with an unchecked device is an explicit, warned
choice. The app must not make
stronger security claims than the implementation supports.
