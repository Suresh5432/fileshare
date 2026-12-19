# Android LAN transfers

The Android client supports one active LAN transfer at a time. On the receiving
device, open Sharely and tap **Receive file**. On the sending device, choose a
file, tap **Discover peers**, select the receiver, then tap **Send file**.
Keep the receiver app open until the transfer completes. Received files are
stored in the app-private `files/received` directory.

Both devices must be on a network that permits UDP broadcast and direct TCP
connections. The receiver advertises its ephemeral TCP port over UDP; peer
discovery uses UDP port `46821`.

This is prototype transport, not production security: the current handshake
does not authenticate peers and transfers the content key in the offer. Use
only on a trusted network and do not send sensitive files until authenticated
device key wrapping and transport security are implemented.

The transport crate now includes an authenticated `Noise_XX` single-stream
adapter for future radio integrations. The Android prototype does not yet use
that adapter.
