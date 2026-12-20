# Working on Sharely

## Workflow: one branch per feature, into `master` by PR

Every feature, fix or doc change goes on its own branch, and reaches `master` only
through a pull request. Nothing is pushed straight to `master`.

1. **Branch from the latest `master`.** Run `git fetch origin`, then
   `git switch -c <type>/<short-name> origin/master`, where `<type>` is `feature`,
   `fix` or `docs` (for example `feature/push-registration`). One feature per
   branch; don't stack unrelated work on a branch that is waiting for review.
2. **Build and verify it on that branch**, with the checks below.
3. **Catch up with `master` before the PR.** If `master` moved, merge it in with
   `git merge origin/master`. Don't rebase or force-push a branch that is already
   pushed. Then regenerate the bindings and rerun the checks.
4. **Push the branch and open a PR into `master`**:
   `git push -u origin <branch>`, then `gh pr create --base master`. The PR
   description says what changed, why, what a reviewer should know, and how it was
   tested.
5. **Merge after CI passes**, then delete the branch.

Branches that change the UniFFI facade all regenerate `bindings/`, and most update
`docs/release/REMAINING_WORK.md`. Whichever branch merges later merges `master` in,
regenerates the bindings and fixes the tracker counts.

## Checks before every PR

These match `.github/workflows/ci.yml`:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
TEST_DATABASE_URL=postgres://sharely:sharely@127.0.0.1:55432/sharely cargo test --workspace
```

Without `TEST_DATABASE_URL`, the server-backed tests print a note and pass without
running. To run them, start a throwaway PostgreSQL first:

```bash
docker run -d --rm --name sharely-test-pg -e POSTGRES_DB=sharely -e POSTGRES_USER=sharely -e POSTGRES_PASSWORD=sharely -p 127.0.0.1:55432:5432 postgres:16-alpine
```

Stop it afterwards with `docker stop sharely-test-pg`.

If the change touches `crates/ffi`, regenerate the bindings and commit them; CI fails
if they are out of date:

```bash
cargo build -p sharely-ffi
cargo run -p sharely-ffi --bin uniffi-bindgen -- generate --library target/debug/libsharely_ffi.so --language kotlin --no-format --out-dir bindings/kotlin
cargo run -p sharely-ffi --bin uniffi-bindgen -- generate --library target/debug/libsharely_ffi.so --language swift --no-format --out-dir bindings/swift
```

Android and iOS app code is built by CI (`android.yml` and the macOS job). If you
can't build it locally, say so in the PR.

## Tracking work

`docs/release/REMAINING_WORK.md` lists what is left before release. When a PR
finishes an item, tick it in that PR, describe what was built, and keep the counts
in the "Where things stand" table right.
