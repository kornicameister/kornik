# Component sources

Declare the source directly on each component. Its links use paths relative to
that source. A link with `source = "."` points at the entire source.

| Source URI | Behavior |
| --- | --- |
| `file://./assets` or `file:///path/to/assets` | Link from a local file or directory. Relative paths start at the configuration checkout. |
| `git+https://example.com/config/fish.git#main` | Check out the pinned Git commit. The fragment names the branch used by sync. |
| `https://example.com/assets/settings` | Cache a remote file on first apply. Append `#sha256=<digest>` to verify its bytes. Change the URI or checksum to select new bytes. |

Git sources also accept `git+ssh://`, `git+file://`, and `git://`. A direct HTTPS
source supplies one file, so its link must use `source = "."`. Plan never
downloads it.

```toml
[[components]]
name = "fish"
source = "git+https://example.com/config/fish.git#main"
links = [{ source = ".", target = ".config/fish" }]
```

Commit `kornik.lock.toml` next to `kornik.toml` with the full Git commit SHA
keyed by component name. When migrating a submodule, take the commit from
the configuration checkout, for example `git rev-parse HEAD:config/fish`.

```toml
[pins]
fish = "0123456789abcdef0123456789abcdef01234567"
```

## Checkout locations and adoption

Kornik stores Git checkouts under
`${XDG_DATA_HOME:-$HOME/.local/share}/kornik/sources/`, in a separate namespace
per configuration checkout. A Git component can specify a `checkout` path
absolute or relative to HOME. Keep machine-specific paths in the configuration
checkout's ignored `profiles/kornik-sources.toml`.

```toml
[checkouts]
fish = "dev/fish-config"
```

For an existing independent checkout, configure its path and run
`kornik adopt --component fish`. The checkout must have the exact configured
origin and pin and be clean apart from ignored files. Adoption preserves its
branch, history and files. An upgrade retains local refs and ignored files and
detaches the active checkout at the accepted pin. If a new commit tracks a
previously ignored file, the upgrade stops before replacing it.

## Applying and updating Git sources

```sh
kornik plan --component fish
kornik apply --component fish
kornik sync --component fish
kornik upgrade --component fish
```

`plan` shows the pin, effective checkout and link plan without fetching or
writing. `apply` uses the exact pin and fetches the commit from the remote only
if it is missing locally. Restore a missing pin from Git or add the intended full
commit SHA to the lockfile before retrying.

`sync` fetches a candidate from the configured branch without advancing the
checkout or pin. `upgrade` checks destination conflicts and accepts only a
candidate that descends from the current pin. It prepares the candidate next
to the active checkout and runs the component's `verify` commands there.
The component's `upgrade` commands run against the activated checkout before
the pin is recorded. Kornik supplies `KORNIK_SOURCE_CHECKOUT` to these commands
and to `prepare` and `apply`.

If activation or lockfile replacement fails, Kornik restores the previous
checkout. After an interruption, run `apply` to recover from the local journal.
The committed lockfile determines which revision recovery keeps. Leave the
checkout location and lockfile in place until recovery completes.

Components that use the older `sources` list still fast-forward clean Git
checkouts on sync. `sync --component homebrew` continues to update the
configured package registry.
