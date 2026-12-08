# Planned migration of Git sources

Fish and Neovim configuration are currently pinned by gitlinks in dotfiles. The migration will read their Git remotes directly and keep each source in a Kornik-managed checkout. Dotfiles will retain the source declarations and lockfile after the submodule migration.

## Checkout location

By default, Kornik will store checkouts under `${XDG_DATA_HOME:-$HOME/.local/share}/kornik/sources/`, with a separate namespace for each configuration checkout. A source can declare an explicit checkout directory instead. This follows [Mason's configurable install root](https://github.com/mason-org/mason.nvim#default-configuration). Keep resolved Git commits in the lockfile so different installations can reproduce the same selection.

Kornik can create a checkout in an empty destination. Reusing an existing checkout requires an explicit choice, a matching origin, a clean worktree, and the expected revision. Report a conflict before updating any other destination.

## Lifecycle

- Declare the remote URL and tracked branch for each component in `kornik.toml`. Record the selected commit in a TOML lockfile. Seed the initial lock with the existing submodule commits so the migration starts from the same revisions.
- On a fresh installation, apply the locked revisions. Existing checkouts with local changes or a different origin stop before activation. Existing user files and links require an explicit migration when they point somewhere else.
- Sync can fetch remote candidates. Upgrade checks that the candidate descends from the locked commit, then advances the managed source and records the new commit in the lockfile. Verify the candidate before publishing the updated lock using an atomic file replacement. Preserve the current revision on failed checks or divergence.
- Fish configuration belongs to the `fish` component. Neovim configuration and Lazy plugin installation belong to the `neovim` component. Set up the selected source and links before applying that component's plugins.

Exercise fast-forward, divergence, dirty checkouts, failure recovery, and fresh installs with disposable Git remotes before migrating real configurations.
