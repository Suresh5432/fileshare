# ADR-0014: Nearby sharing in the browser

The apps find each other by UDP on the local network. A web page can neither send UDP nor
accept connections, so `/l/nearby` finds other browsers through the server and then sends
files directly with WebRTC. It finds browsers only, not the apps.

## Who sees whom

The visitor chooses, and is listed only while the page is open (45 seconds at most after it
stops asking for news):

- **Anyone nearby**: browsers on the same public address (IPv6: the same /64). Works
  without an account. Everyone behind one address counts, so an office, a café or a mobile
  network that shares addresses shows strangers, and the page says so. One device on IPv4
  and another on IPv6 do not find each other this way.
- **My friends**: the account's other devices, friends (ADR 0015) and contacts, on any network. Contacts are
  shown only when each has the other, and only they learn the device id.
- **Room code**: six characters, about a billion codes. Works on different networks.

Someone signed in is visible to their own people in every mode. The server learns the ids of
a visitor's contacts' devices while the page is open.

The account's Send and Receive screens do both the first and the last while one of them is
open: the browser can be seen on the same connection, and a radar shows who else can.
Receive also shows the room as a QR code, so that someone can scan it and send without an
account. A switch turns this off. Leaving both screens ends it, once what is under way is
done. Send is set to everyone on the radar until someone is chosen; each is offered the
file and has to accept it. `/l/nearby` remains for the code and for people without an account.

Whoever is signed in is shown by username, which the server adds, so it cannot be made up;
others get a random name. After a file went between two people who are signed in, the page
offers to add the other as a friend. The two still have to agree.

`nearby_peers` and `nearby_messages` (migration 0020) are unlogged tables. The address and
the room code are kept only as hashes under the server's URL key. An
`X-Forwarded-For` from a proxy the server was not told to trust switches the first mode off,
as otherwise all visitors would appear to share the proxy's address.

## A transfer

1. Each page makes a P-256 key pair when it opens. Messages between two pages are sealed
   with AES-256-GCM under a key from ECDH and HKDF, bound to their direction. The server
   passes them on.
2. The sender offers the file: name, size and a fresh content key. Nothing else happens
   until the receiver accepts.
3. The two connect over WebRTC and the file goes across in the same encrypted chunks links
   use. The receiver reports each saved chunk, and at most eight are under way, so neither
   side holds the whole file in memory for the other.
4. When no direct connection comes about in ten seconds, the sender makes a one-download
   link and passes its key in a sealed message. The link is deleted afterwards. The limits
   on links apply then, 512 MiB without an account.

## What is proven

Between an account's devices, or contacts, the offer is a share header (ADR 0002): signed by
the sender and readable only by the receiving device. The server cannot read the file or
pretend to be either.

Between strangers nothing proves who the other side is, and the page says "Not verified".
A server that swapped the public keys could read such a file. It also serves the page's
code, so the keys alone could not rule this out.

## Addresses

A direct connection tells each side the other's network address. Browsers hide the local one
behind a random name. No STUN server is set by default: browsers on different networks then
nearly always use the link. `SHARELY_STUN_URLS` names servers that help them connect
directly; whoever runs those sees the visitors' addresses.
