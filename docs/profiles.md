# Workstation profiles

Kornik starts with the shared components in `kornik.toml`. A named profile can inherit layers and override settings for a narrower purpose, site, or machine. Kornik resolves the effective configuration before planning an operation.

## Layer order

The shared components apply first. Kornik walks the selected profile's `extends` list left to right, resolving each parent's own parents first. Each layer applies once and the selected profile applies last. An unknown inherited layer or an inheritance cycle stops resolution before changes.

The last layer that defines a setting wins. Omitted fields inherit the earlier value. An explicit `false` overrides an earlier `true`. New components append in layer order.

| Component field | Merge behavior |
| --- | --- |
| `platform`, `requires_profile`, `sync_profile_registry`, `source`, `checkout` | Replace when specified. Use `platform = "any"` to remove a platform restriction. |
| `directories` | Merge by destination path. |
| `links`, `link_children` | Merge by destination target. |
| `tools` | Merge by tool name. |
| `prepare`, `apply`, `upgrade`, `verify`, `sources`, `clean` | Replace the whole list when specified. |

Switching a component from a Git URI to a local or HTTPS file clears its inherited Git checkout path and verification commands. Use an explicit empty list to clear an inherited collection. A later keyed entry replaces the earlier entry with the same key. Other entries keep their order and value.

## Example

The shared configuration contains Fish and Neovim. The development layer selects an alternate Neovim directory. The workstation layer overrides that directory again and leaves Fish and any other inherited Neovim settings in place.

```toml
[[components]]
name = "fish"
links = [{ source = "config/fish", target = ".config/fish" }]

[[components]]
name = "neovim"
links = [{ source = "config/nvim", target = ".config/nvim" }]

[[profiles.development.components]]
name = "neovim"
links = [{ source = "config/nvim-development", target = ".config/nvim" }]

[profiles.example-workstation]
extends = ["development"]

[[profiles.example-workstation.components]]
name = "neovim"
links = [{ source = "config/nvim-workstation", target = ".config/nvim" }]
```

With `example-workstation` selected, `kornik plan --component fish --component neovim` shows the shared Fish link and the workstation-specific Neovim link.

## Local configuration

Run Kornik from a configuration checkout or select one with `kornik --repo PATH`. Kornik finds the nearest `kornik.toml` in the current directory or an ancestor, then tries `~/.dotfiles/kornik.toml`. Use `--config FILE` to choose the file explicitly.

Put private `[profiles...]` entries in an ignored `profiles/kornik.toml` under the checkout. Without this file, Kornik checks `${XDG_CONFIG_HOME:-$HOME/.config}/kornik/profiles.toml`. The optional `KORNIK_PROFILES_FILE` overrides both locations. Private definitions add profiles or overlay same-name shared layers. An explicit private `extends` replaces its shared list. Keep real workstation fingerprints, profile names, and mappings out of public source control.

With `[profile] kind = "dotfiles"`, Kornik looks for an ignored `profiles/profile-map.tsv` or falls back to `${XDG_CONFIG_HOME:-$HOME/.config}/dotfiles/profile-map.tsv`. Put a single absolute path to the private registry checkout in a file named `homebrew-registry` next to the map. Kornik reads `common/Brewfile` and `<name>/Brewfile` from the registry and applies the shared manifest first. Existing setups without the registry file can keep their local Brewfile layout. A missing selected manifest stops apply and upgrade.

Set `sync_profile_registry = true` on the Homebrew component to include the registry when that component is synced. Sync fast-forwards a clean checkout and can fetch a selected Brewfile that is still missing locally. Sync leaves package installation and the last applied revision untouched. Upgrade applies packages using the current files in that checkout. Profile layers merge Kornik component settings and leave the executable Ruby inside the Brewfiles to Homebrew.

See [managed Git sources](git-sources.md) for checkout overrides and how source-relative links are resolved.
