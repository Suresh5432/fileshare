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
account. Both have a choice of who can see the browser, kept in that browser: everyone, which
is the start; contacts only, which are friends and contacts added by account id, not mere
members of the same group; or friends. The last two are not listed for the network, so they
neither show nor see strangers there. Changing it waits for a file that is on its way. A
switch turns all of this off. Receive shows the room as a receive code too, and Send takes
one, typed or scanned with the camera (codes are read by `read_qr_code` in the page's
WebAssembly, as few desktop browsers read them): it then looks in that room
instead of its own, and chooses the person there if there is one. After a scan the
chosen file is offered to them at once; they still accept it. Pressing someone on
either radar asks them to connect. Once they accept, both can send, and files between them are
taken without asking each time, as the messages are sealed for exactly these two pages. It
lasts until one of them disconnects or leaves; nothing about it is stored.

A connection has a page of its own, there only while it lasts: who is in it, its ID, and the
files that went either way as a conversation. It is a mesh without an owner. Whoever is let in
is introduced to the rest (`circle`, a list of page ids) and each pair then talks directly. An
introduction only counts from someone this page is connected with. While connected the page
stays visible on every screen.

The connection ID has 10 letters. The first six are a room, made for the connection, that
everyone in it moves to (`POST /v1/nearby/room`, limited like arrivals), so they see each other
from different networks too. The last four never reach the server: a newcomer sends the whole
ID in a sealed message, and is let in without a question if it is right. So the ID and its QR
code are an invitation, for anyone who has them, until the last two part. Accepting someone
also trusts whoever the others bring, which the question says. If two connections grow
together the smaller ID stays. Someone out of sight for 20 seconds counts as gone, which leaves
time to change rooms or to reload the page. For a reload the tab keeps the ID, its last page id
and the names of the people and files in `sessionStorage`; the new page draws the connection
from that at once, and joins again with both, and takes
the place of the old one. A file whose channel broke is offered again, up to three times. Chunks are
encrypted and decrypted several at a time. When both pages say `fast` while they connect, they
use AES-256-GCM (cipher 2), which the browser does itself on other threads, and up to 16 chunks
are under way before the first is saved; a page from before answers nothing and gets
ChaCha20-Poly1305 and 8, as before. Links made in a browser use cipher 2 as well, and their
chunks are uploaded and downloaded four at a time, the first download on its own. Leaving both screens ends it, once what is under way is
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

## The apps

Since 2026-12-27 the Android and iPhone apps join the same rooms, with the same messages
(`crates/ffi/src/rooms.rs`). They have no WebRTC: they answer the offer of a direct
connection with an empty one, and the browser then sends a link, as in step 4. As senders
they send the link at once. Two apps on one Wi-Fi still find each other without the server.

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
