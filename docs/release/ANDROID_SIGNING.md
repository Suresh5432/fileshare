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

1. build `assembleRelease`;
2. build `bundleRelease` for Play Store upload;
3. set `SHARELY_ANDROID_VERSION_CODE` and `SHARELY_ANDROID_VERSION_NAME` for the release candidate;
4. inspect the APK with `apksigner verify --verbose`;
5. list the certificate with `apksigner verify --print-certs`;
6. verify package name and version code;
7. verify release artifacts are reproducible from the recorded commit;
8. upload the AAB to a closed/internal track and test upgrades.
