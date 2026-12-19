# Android LAN transfers

The Android client supports one active LAN transfer at a time. On the receiving
device, open Sharely and tap **Receive file**. On the sending device, choose a
file, tap **Discover peers**, select the receiver, then tap **Send file**.
Keep the receiver app open until the transfer completes. Received files are
stored in the app-private `files/received` directory.

Both devices must be on a network that permits UDP broadcast and direct TCP
connections. The receiver advertises its ephemeral TCP port over UDP; peer
discovery uses UDP port `46821`.

Each device has its own signing and encryption keys. Before an offer, the two
devices exchange public keys; the sender wraps the share's content key to the
receiver's key and signs the offer and the chunk index, and the receiver returns
a signed receipt. The content key never crosses the network in the clear.

The app's `send_file` and `receive_file` still trust peers on first use: they
accept whichever device answers and show its fingerprint after the transfer.
Compare it with the fingerprint shown on the other device; until then an attacker
on the network path could substitute their own keys. The client now has contacts
(`add_contact`, `save_peer_as_contact`, `verify_contact`) and contact-only
transfers (`send_file_to_contact`, `receive_file_from_contacts`), and
`recipient_statuses` reports each recipient's delivery state; the app has no
screens for them yet (ADR 0009). The app also opens `SharelyClient` without a platform keystore, so the
device key seed is stored unsealed in app-private storage; moving to
`SharelyClient.withKeystore` with an Android Keystore adapter fixes that.

The transport crate now includes an authenticated `Noise_XX` single-stream
adapter for future radio integrations. The Android prototype does not yet use
that adapter.
