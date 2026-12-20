# Android signing procedure

## Separation of keys

Use separate credentials for:

- debug builds;
- Play App Signing upload credentials;
- Play-managed app-signing key;
- CI signing (never debug credentials).

The release keystore must not be committed to Git or copied into CI logs. CI should build
a signed artifact only in an approved secret-bearing environment.

## Local setup

Create a release keystore outside the repository. Add signing credentials to the Gradle
environment or a protected signing keystore rather than `build.gradle.kts`.

Examples of environment inputs:

- `SHARELY_UPLOAD_KEYSTORE`
- `SHARELY_UPLOAD_KEY_ALIAS`
- `SHARELY_UPLOAD_STORE_PASSWORD`
- `SHARELY_UPLOAD_KEY_PASSWORD`

## Recommended Gradle integration

Store the secret paths and passwords as environment variables or CI secrets. Configure a
release signing block only when all required values are present. Fail the build instead of
falling back to a debug key.

## Verification

Before release:

1. build `bundleRelease` for Play and `assembleRelease` for direct APK verification;
2. inspect the APK with `apksigner verify --verbose`;
3. verify the AAB archive and signature with `unzip -t` and `jarsigner -verify`;
4. list the APK certificate with `apksigner verify --print-certs` and the AAB
   certificate with `keytool -printcert -jarfile`;
5. verify package name and version code from the APK;
6. verify release artifacts are reproducible from the recorded commit;
7. upload a closed-track build and test upgrades.
