# Android signing evidence

Create one result record per release candidate:

`android-<version>-<git-shortsha>.md`

Required fields:

- Git commit
- Rust library commit
- APK SHA-256
- Package name
- Version name
- Version code
- Upload certificate SHA-256
- Play App Signing upload certificate identity
- `apksigner verify --verbose` result
- Play closed/internal track
- Upgrade test
- Artifact download or protected workflow run ID

Do not commit a keystore, key password, alias secret or certificate private key.
