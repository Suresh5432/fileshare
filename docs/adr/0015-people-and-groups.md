# ADR-0015: People and groups

Exchanging files used to need each side to copy the other's account ID. The web account now
adds a person by username or email address, and groups people so that one file goes to all.

## Agreeing

- A request names an account; the other person accepts or declines. Only the username is
  shown to them, not the email address. Declining is not told to the asker, whose later
  requests stay out of sight. If the one who declined asks instead, the two are connected.
- An account needs a username to ask, and may ask 50 times a day, invitations included.
- A group has one owner, who invites people they are connected to, up to 20 with the owner.
  An invitation has to be accepted. Every member can send to the group. Members can leave,
  and the owner can take someone out or delete the group.

The server keeps this (`connections`, `share_groups`, `share_group_members`, migration
0021), so it is there in every browser that signs in. It therefore knows who is connected
to whom and the names of groups. Deleting an account deletes its part.

## Friends from the address book

A page cannot read an address book by itself. Chrome on Android lets the person pick contacts
(the Contact Picker); elsewhere they open a `.vcf` or `.csv` file their phone or mail service
saved. `POST /v1/people/find` answers which of up to 1000 addresses a day belong to accounts.
They are sent as they are: a hash of an address or number is easily guessed, so it would only
look safer. An account can switch off being found (`PUT /v1/people/findable`, migration 0029);
then its address does not work for a request either. Whoever is not found can be invited, from
the person's own mail or messages app. Accounts have no phone numbers yet, so contacts are
only found by email address; the lookup takes numbers with a country code for when they do.

Where the operator set it up, someone can connect Google instead: the page goes to Google and
back with a code (OAuth with PKCE, scope `contacts.readonly`), and the server, which holds the
client secret, reads the names, addresses and numbers once (`POST /v1/people/google`), hands
them to the page and gives the access back. It stores nothing, but does see them, which is
the price of running no Google script on the page and keeping its Content-Security-Policy.

## Public groups and the admin

The owner is shown as the group's admin and decides two things, when starting the group or
later (`PUT /v1/groups/{id}`, migration 0027):

- Private, the default, or public. The admin's friends can find a public group by name
  (`GET /v1/groups/public`: its name, admin and size, not its members) and join it without
  an invitation, up to the same 20 people. A public group can be started alone. Whom the
  admin took out can only come back when invited.
- Whether only the admin can send. The server refuses messages from the others. For files the
  pages do not offer the group, but a member can still send to another member's devices.

What is written in a public group is encrypted as in any other, but any
friend of the admin can join and read on from there. People known only from a public group are not trusted: files from them are
never saved without asking.

## Blocking

An account can block someone (`PUT` and `DELETE /v1/people/{id}/block`, migration 0030). The
server then refuses messages, edits, reactions, files and connection requests between the two,
in both directions, and shows neither to the other nearby, online, or when looking for
contacts. They stay friends and keep their chat, so unblocking brings all of it back. The one
who is blocked is not told, but can tell from a message that is refused. In a group both are
in, each still sees what the other writes there, but no files from the other. Not covered: a
browser without an account on the same network, and share links, which work for anyone.

## Files

Files go through the mailbox as before (ADR 0010), sealed to the devices each recipient has
at that moment. They wait up to the plan's days for someone who is away. The inbox shows a
file's name and size, and nothing is downloaded until it is accepted. Declining reports it
as fetched, so the server can delete it.

A file that was accepted goes to the browser's downloads without a dialog, unless it is over
1 GiB, which is better written straight to its place. A switch, off at first and kept in the
browser, saves files from own devices and connected people without asking while the page is
open, here and on the Nearby page. Files from anyone else always ask.

A plan limits the devices one upload is for, so a file for more is encrypted and uploaded
once for every such set of devices, each counting against the quota. Someone who joins a
group later does not get earlier files.

## What the server is trusted with

Each person becomes a contact in the browser, with a device chain that is verified and then
pinned (ADR 0009). The server still says which account a username means, and who is in a
group, so a dishonest one could name another account. It also serves the page's code. Whoever
does not want to rely on this adds the person by the account ID they give directly.

## The apps

The apps have contacts and recipient groups of their own, kept on the device. They do not
also use the requests and groups described here, with the same calls to the server
(`crates/ffi/src/people.rs`): a friend becomes a contact with a pinned device chain, and
one who is only in a shared group is known for that group's files, but not listed as a
contact. The phone apps can look for friends in the address book, once the user allows it:
they send the email addresses to the server, at most once a day.

## Who a device nearby is

Between apps, nearby files go straight from device to device, and a device that is no contact
used to be "Unknown device". Now each side introduces itself by its account's username (the
`name` of its `DeviceRecord`), and a receiver open to anyone says the same name in its answer
to a search. That name is only a claim: it is shown, and never trusted. For a device it
exchanged a file with, an app asks `POST /v1/people/devices`, and the server answers with the
account's ID, username and picture. Only that answer names someone for sure and lets the app
offer "Add friend", which is the usual request by username. A device ID follows from the
device's keys and is not guessable, so the question can only be asked about a device one has
met; 500 a day, and never about a blocked account. The apps keep the answers, for a day, or
ten minutes when there was none.
