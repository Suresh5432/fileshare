# PostgreSQL backup and restore

## Backup

Run:

```sh
DATABASE_URL='postgres://...' OUT_DIR='/protected/backups' scripts/backup-postgres.sh
```

With `deploy/compose.single-host.yml` the `backup` service runs this once a day into
`deploy/backups` (runbook, "Everything on one machine").

The custom-format dump is written with a UTC timestamp. Encrypt and replicate the dump
outside the application host. Backups must exclude command-line credentials from logs.

## Restore

1. Stop application traffic.
2. Confirm the target database and the dump identity.
3. Restore with:

```sh
SHARELY_CONFIRM_RESTORE=1 DATABASE_URL='postgres://...' scripts/restore-postgres.sh /protected/backups/sharely.dump
```

   With `deploy/compose.single-host.yml` and a backup bucket, fetch the dump first, in
   the `backup` container, and check it against its checksum:

   ```sh
   sh /usr/local/bin/backup-to-bucket.sh get /tmp/sharely-<stamp>.dump
   sh /usr/local/bin/backup-to-bucket.sh get /tmp/sharely-<stamp>.dump.sha256
   sha256sum /tmp/sharely-<stamp>.dump    # must equal the .sha256 file's contents
   ```

4. Run migrations only through the server process.
5. Verify `/readyz`.
6. Verify a billing, mailbox and relay smoke test.
7. Resume traffic gradually.

## Retention

The server runs bounded expired-row cleanup every five minutes:

- relay presence;
- relay signals;
- expired mailbox shares.

Mailbox chunks are removed by the database foreign key `ON DELETE CASCADE`.

Production systems should also run separate backup retention and encryption policies.
