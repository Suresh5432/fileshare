# ADR-0016: The profile page

The account page's profile screen (`/l/dashboard#profile`; `/l/profile` leads there) shows an account's picture, username, email address and age, and what it sent
and received in the web pages. The settings are next to it.

## Pictures

There are 40, drawn by the pages from parts (`apps/web-link/src/lib/avatars.js`). The server
keeps only a number (`accounts.avatar`). Nobody uploads images: that would need moderation,
and storage for something the server can read. Friends, group members and people
nearby see the picture along with the username.

## History

A browser reports each transfer it completed: direction, size and how long it took, without
pauses. Only the browser knows the time, and nearby files never reach the server. Reports
are the account's own claim, shown to nobody else, and nothing is decided by them.

- **No file names and no other person** are reported. The server must not learn names, and
  the inbox already keeps them sealed. The Send and Receive screens list names, and whom
  each file went to or came from, from a list that only the browser has: the newest 300,
  encrypted like the notifications, cleared by the user or at sign-out. So it does not
  follow the account to another browser. Only files that arrived are in it.
- The newest 500 transfers are listed; totals count all. The account can clear both, and
  deleting the account deletes them.
- Not counted: transfers before migration 0022, in the apps, without an account, and what
  others download from a link. A file sent to a large group in several uploads counts once
  for each.
