# ADR-0013: Password sign-in, and sharing without an account

Accounts are device chains (ADR 0005), and only a device already in one can add another.
That is safe, but it made the web account ask people for account IDs, device names and
seeds. The web account now takes an email address or phone number, a username and a
password, and signs in with any of the three names and the password. They do not replace device
keys: they unlock a sealed device key, which lets a new browser add itself to the chain.

## What is stored

| | Where | Opened by |
|---|---|---|
| vault key, 32 random bytes | server, sealed twice | the password; the recovery code |
| seed of one of the account's devices, with the account id | server, sealed | the vault key |
| vault key | each browser that signed in, sealed like its own seed | that browser |

The server checks a *proof* and stores its BLAKE3 hash. From a password, Argon2id (64 MiB,
three passes, with a random salt per account) gives a master key; BLAKE3 key derivation turns
it into the proof, which is sent, and the *lock*, which never leaves the device. A
recovery code is 160 random bits, so it is only hashed. Boxes are XChaCha20-Poly1305 with a
random nonce, bound to their purpose. The code is `crypto::login`.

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

## Consequences

- A strong password now matters. Someone with a copy of the database can guess at it, at
  one Argon2id run a guess, and success opens the account. The same is true of the
  operator. Accounts without a login are unaffected, and the apps do not set one.
- Signing in does not reveal whether a name has an account. Creating an account does.
- Nothing confirms that an email address or phone number is the person's own: that needs a
  service that sends messages. It is a name to sign in with, and no more: it proves
  nothing, resets nothing, and the server writes to nobody. Someone can therefore claim an
  address that is not theirs, which keeps its owner from using it here.
- Guessing online is limited per client address and, always, per account: 20 attempts,
  then one a minute. Someone can use this to delay a person's sign-in, but not the
  browsers already signed in.
- Nobody can reset a password for someone, and a code sent by email could not either: the
  password locks a key that the server cannot open. The recovery code or any signed-in browser can set a new
  one; without either, and without another device, the account is lost.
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
