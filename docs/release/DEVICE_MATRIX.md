# Real-device launch matrix

## Required execution

The device matrix is a manual release gate. It must be executed before public launch.
Automated unit tests are insufficient for network, OS lifecycle and hardware behavior.

Record results in `docs/release/device-results/` by release candidate and commit. Do not
claim a test passed until the artifact has a test log or recorded output.

## Matrix

| Sender | Receiver | Network | Scenario | Result |
|---|---|---|---|---|
| Android API 26 | Android API 26 | Permissive WLAN | 1 GB transfer, complete | Not run |
| Android API 26 | Android API 35 | Permissive WLAN | 1 GB transfer, complete | Not run |
| Android API 35 | Android API 35 | Permissive hotspot | 1 GB transfer, complete | Not run |
| Android API 35 | Android API 35 | WLAN with multicast blocked | Peer discovery failure | Not run |
| Android API 35 | Android API 35 | Permissive WLAN | Receiver app process killed, resume | Not run |
| Android API 35 | Android API 35 | Permissive WLAN | Disconnection and route recovery | Not run |
| Android API 35 | Android API 35 | Permissive WLAN | 10 GB source, reject or bounded handling | Not run |
| Android physical | Android emulator | Permissive host network | Loopback-equivalent smoke test | Not run |
| Android | iPhone | Hotspot | Best-effort fallback; mailbox fallback | Not run |

Minimum matrix coverage should include one low-API device and one current-API device.
Where physical iOS hardware is unavailable, mark iOS results blocked and do not promote
the Android transfer claim to universal cross-platform support.

## Required evidence

For every run, record:

- release candidate and Git commit;
- app build number and Rust library commit;
- Android API level and device model;
- OS and network type;
- file size and chunk size;
- start/end time;
- observed throughput;
- sender and receiver logs;
- screenshot or output for success/failure;
- whether the app or OS killed the process;
- resulting receiver file hash;
- whether resume reused an existing bitmap.

Use `docs/release/device-results/README.md` as the required record format.

The file hash for the received file must match the source file hash.

## Failure replay

For every real-device failure:

1. reproduce the failure on a seeded simulator configuration;
2. add the seed/configuration to `crates/core/src/sim.rs`;
3. add a test asserting convergence or detecting the missing invariant;
4. link the simulator test, commit and device evidence in the result record.

Use `SimResult::replay_key()` to include the seed, ticks, delivered/dropped chunks and
restart outcome in the incident record.

## Pass criteria

- 1 GB transfer completes over a permitted WLAN;
- source and received file hashes match;
- kill/resume does not retransmit or write duplicate chunks;
- no source corruption or receiver hang remains after restart;
- blocked-network behavior fails clearly;
- all device failures are either fixed or recorded as launch-blocking residual risk.
