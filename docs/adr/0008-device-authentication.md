# ADR-0008: Device authentication

Accounts are device chains (ADR 0005). The server verifies chains with the same
`crypto::chain` code clients use and accepts updates only as extensions of the
chain it holds (`PUT /v1/accounts/{user_id}/chain`), so it cannot roll an account
back past a revoke. Chain updates need no token: each new entry is signed by an
active device.

Devices log in without passwords (a password only helps a browser become a device,
ADR 0013):

1. `POST /v1/auth/challenge` with the device id returns a random 32-byte nonce,
   valid for two minutes and usable once.
2. The device signs `sharely-server-auth/v1 || nonce || device_id` with its Ed25519
   key (signature context `auth-challenge`) and sends it to `POST /v1/auth/token`.
3. The server returns a random bearer token valid for 15 minutes and stores only its
   BLAKE3 hash. Renewing means signing a new challenge.

Revoking a device in the chain deletes its tokens at once. Every per-user endpoint
(presence, signals, mailbox, entitlement, purchases, checkout) takes the device and
account from the token, never from the request: a device may only publish its own
presence and read its own signals, the signal sender is the authenticated device,
and mailbox shares belong to the creating account.

Device chains are public (`GET /v1/accounts/{user_id}/chain`) because contacts need
them to encrypt to an account's devices, and verify them themselves.
