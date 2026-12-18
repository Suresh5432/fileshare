# Feature branch workflow

Implement each feature on its own branch, then merge the completed feature into
`master`.

1. Start from an up-to-date `master` and create a descriptive branch named
   `feature/<short-feature-name>`.
2. Keep the branch scoped to one feature. Update the relevant documentation in
   `docs/` as part of the feature.
3. Run the tests and checks relevant to the change before merging.
4. Commit only the feature's files. Do not include unrelated or pre-staged
   worktree changes in the feature commit.
5. Merge the completed branch into `master`, verify the merge, and retain the
   feature branch for history.

For changes already in progress when this workflow is adopted, first establish
their scope and preserve unrelated worktree changes before committing or
merging them.
