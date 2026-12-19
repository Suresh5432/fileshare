# Device result records

Create one Markdown record per release candidate here.

Recommended filename:

`<version>-<git-shortsha>-<date>.md`

Minimum record:

```markdown
# Sharely <version> device results

- Git commit:
- Rust library commit:
- Test date:
- Tester:
- Network environment:

| Scenario | Sender | Receiver | Result | Evidence |
|---|---|---|---|---|
| 1 GB LAN |  |  | Not run |  |
| Kill/resume |  |  | Not run |  |
| Network recovery |  |  | Not run |  |

## Failures

No results recorded.
```

## Required pass evidence

A `Pass` row is valid only with:

- exact Git and Rust library commits;
- sender and receiver device models and OS/API levels;
- app build number and Rust library commit;
- network type and multicast status;
- file size and chunk size;
- start/end time and throughput;
- source and receiver SHA-256 hashes;
- sender and receiver logs;
- screenshot or command output;
- restart/kill state, when applicable;
- existing-bitmap reuse status, when applicable.

Do not convert a successful emulator, simulator or CI run into a physical-device pass.
For every physical-device failure, include:

- the fixed replay seed or configuration;
- the simulator test added under `crates/core/src/sim.rs`;
- the merged fix commit;
- the replay key returned by `SimResult::replay_key()`;
- the re-run physical-device evidence.

Use `Not run` or `Blocked` while evidence is missing. Repository automation must not
claim a device test passed based on documentation alone.
