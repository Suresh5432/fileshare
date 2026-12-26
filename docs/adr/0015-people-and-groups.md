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
use requests or these groups yet. Both sides of a file must know each other, so an app user
has to add the web user's account ID as before.
