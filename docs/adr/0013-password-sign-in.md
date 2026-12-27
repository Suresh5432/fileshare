# ADR-0013: Password sign-in, and sharing without an account

Accounts are device chains (ADR 0005), and only a device already in one can add another.
That is safe, but it made the web account ask people for account IDs, device names and
seeds. The web account now takes an email address, a username and a
password, and signs in with either name and the password. They do not
replace device keys: they unlock a sealed device key, which lets a new browser add itself to the chain.

## What is stored

| | Where | Opened by |
|---|---|---|
| vault key, 32 random bytes | server, sealed | the password |
| the same vault key, if the email address was confirmed | server, sealed | `SHARELY_RECOVERY_KEY`, after an emailed code |
| seed of one of the account's devices, with the account id | server, sealed | the vault key |
| vault key | each browser that signed in, sealed like its own seed | that browser |

The server checks a *proof* and stores its BLAKE3 hash. From a password, Argon2id (64 MiB,
three passes, with a random salt per account) gives a master key; BLAKE3 key derivation turns
it into the proof, which is sent, and the *lock*, which never leaves the device. Boxes are
XChaCha20-Poly1305 with a random nonce, bound to their purpose. The code is `crypto::login`.

## Signing in

1. `POST /v1/auth/salt` gives the salt for a name. For a name nobody has it makes one up,
   the same each time. `POST /v1/auth/login` with the name and proof returns the sealed
   boxes.
2. The browser opens the seed, checks that the server names the account sealed with it,
   and signs in as that device (ADR 0008).
3. As that device it adds itself, with a key of its own, and sends the stored notes again
   for the new device. Each browser is listed and can be removed like any device.

Signing out reverses this: the sealed device's key removes the browser from the chain. If
the browser *is* the sealed device it cannot remove itself, so it is *parked*, and the next
sign-in takes its place, waiting files included. When the sealed device is removed, a
browser holding the vault key seals its own seed instead.

## Codes by email

With `SHARELY_SMTP_URL`, `SHARELY_MAIL_FROM` and `SHARELY_RECOVERY_KEY` set, an email
address has to be confirmed with a 6-digit code before an account can use it, and a code
sent there later sets a forgotten password. A code works once, for ten minutes and five
tries; one address gets five at once and then one in half an hour. The server stores only a
keyed hash of it.

A code can only let someone back in if the server can hand over what the password would have
opened. So the browser gives it the vault key, which it stores sealed under
`SHARELY_RECOVERY_KEY`, and `POST /v1/auth/reset` returns it for a right code. **For these
accounts the operator can open the vault, and with it the account.** An earlier version
gave people a recovery code to keep instead, which avoided this; it was dropped because
people lose such codes and expect an email. The privacy policy says so. A copy of the
database alone still opens nothing: the key is not in it.

Before a code goes out, the server asks the name servers whether the address's domain takes
email, and the page asks about addresses that look like a slip, such as `gmial.con`. If the
mail service refuses the address, the page says so. A wrong name at a real domain cannot be
told apart: no code arrives, and no account is made.

Phone numbers are not taken. Confirming one needs a paid SMS service, and without that
anyone could claim another person's number, which its owner could then not use.

## Consequences

- A strong password now matters. Someone with a copy of the database can guess at it, at
  one Argon2id run a guess, and success opens the account. Accounts without
  a login are unaffected. The apps can sign in, make an account and set a password as the
  pages do, and can still make an account without one.
- Signing in does not reveal whether a name has an account. Creating an account does.
- Whoever can read the person's email can take the account over, as with most services.
- Without mail configured, nothing confirms that a contact is the
  person's own. It is then only a name to sign in with.
- Guessing online is limited per client address and, always, per account: 20 attempts,
  then one a minute. Someone can use this to delay a person's sign-in, but not the
  browsers already signed in.
- `SHARELY_RECOVERY_KEY` must be kept for the life of the deployment, apart from the
  database backups. Without it no password can be reset until its owner saves their address
  again under "Sign-in".
- Any device of the account can replace the login, as it can already add devices.
- If an app removes the sealed device, password sign-in stops until a signed-in browser is
  opened, which repairs it.

## Sharing without an account

A file can be shared by link without an account; everything else needs one.
`POST /v1/guest/links` answers with a token that can upload to that one link and delete it.
The server stores only its hash, as the link's owner. As anyone can call it, guest links
hold up to 512 MiB, last up to three days, may take 5 GiB together, and each client address
gets 1 GiB a day. An upload left unfinished goes after six hours. `SHARELY_GUEST_LINKS=off`
turns it off. As with any link, the operator cannot see what is shared, so reports about a
link are the only way to learn that it is misused.
