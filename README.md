# Kornik

Kornik is a personal dotfiles manager. It reads workstation configuration, previews the changes, and applies the components you select. The dotfiles repository holds the configuration. Kornik provides a native executable for macOS.

## Install

After the first release, download its standalone `install.sh` from [GitHub Releases](https://github.com/kornicameister/kornik/releases) and pass the desired version to the script.

```sh
bash install.sh v0.1.0
```

The script selects the Mac architecture, verifies the binary's SHA-256, and replaces the previous executable in `~/.local/bin` after verification. To choose another directory, set `KORNIK_INSTALL_DIR`.

The Homebrew tap is in this repository. The version becomes available through Homebrew after the release's formula pull request is merged.

```sh
brew tap kornicameister/kornik https://github.com/kornicameister/kornik.git
brew install kornicameister/kornik/kornik
```

The equivalent Brewfile entries are:

```ruby
tap "kornicameister/kornik", "https://github.com/kornicameister/kornik.git"
brew "kornicameister/kornik/kornik"
```

The two install paths use the same release binaries. Rust and asdf are only needed to build Kornik from source. A component that declares toolchain versions also uses an existing asdf installation when applied or upgraded.

## Configure a workstation

Run these commands from the dotfiles checkout:

```sh
kornik profile
kornik plan
kornik apply --component files
kornik sync --component fish
kornik upgrade --component fish
kornik upgrade --component homebrew
```

Kornik looks for `kornik.toml` in the current directory and its parents, then in `~/.dotfiles`. Use `--repo DIRECTORY` to select a checkout, or `--config PATH` to select a file. Components run in configuration order. `plan` previews all available components by default. Mutating commands require an explicit `--component` or `--all`.

See the [component source guide](docs/git-sources.md) for Fish and Neovim. See the [profile and component configuration guide](docs/profiles.md) for private layers and merge behavior. An ignored checkout-local `profiles/kornik.toml` can supply private layers without setting environment variables. The native dotfiles provider can read an ignored checkout-local `profiles/profile-map.tsv` and adjacent Brewfiles, with the XDG configuration layout available when the checkout layout is absent. The shared Brewfile belongs beside the local mapping. File targets are relative to the home directory. The plan reports conflicting destinations and refuses to traverse symlink ancestors. Kornik can re-point links already managed by the same checkout. Cleanup only removes dangling links back into the configuration checkout from explicitly listed directories. Managed Git sources use the branch declared in the component URI.

In an interactive terminal, Kornik uses color, icons, and a progress bar for changes. Set `NO_COLOR=1` to keep the progress indicators without color. Redirected output stays plain text.

Run a package component that provisions asdf before applying components that declare toolchain versions on a fresh machine. `upgrade` executes the configured refresh commands and applies the selected toolchain pins. Edit a pin to move that toolchain to another version.

## Develop

From this repository, use the Rust version in [`.tool-versions`](.tool-versions):

```sh
asdf plugin add rust https://github.com/code-lever/asdf-rust.git
asdf install rust
asdf exec cargo fmt --all --check
asdf exec cargo clippy --workspace --locked --all-targets -- -D warnings
asdf exec cargo build --release --locked
bash tests/manager.sh "$PWD/target/release/kornik"
bash tests/layers.sh "$PWD/target/release/kornik"
bash tests/native_profile.sh "$PWD/target/release/kornik"
bash tests/tools.sh "$PWD/target/release/kornik"
bash tests/git_sources.sh "$PWD/target/release/kornik"
bash tests/component_sources.sh "$PWD/target/release/kornik"
bash tests/terminal.sh "$PWD/target/release/kornik"
bash tests/bootstrap.sh "$PWD/install.sh" "$PWD/target/release/kornik"
bash tests/formula.sh "$PWD/scripts/generate-formula.sh"
bash tests/distribution.sh
```

## Release

An approved `vX.Y.Z` tag must point to a commit reachable from `main` with the same version in `Cargo.toml`. CI builds and tests both native macOS binaries with the Rust version in `.tool-versions`. It also installs and tests the formula against local fixtures on disposable Apple Silicon and Intel runners.

After the tests pass, the release job publishes the two binaries, their SHA-256 manifests, and `install.sh`. A retry verifies the existing release assets and preserves the published bytes. Promotion downloads and verifies the published files before creating a pull request that changes only `Formula/kornik.rb`.

To retry just the promotion, run the `Kornik` workflow on `main` with the existing release tag. The workflow reuses the version's branch and open pull request. If the same formula is already on `main`, promotion completes without a change.

Allow GitHub Actions to create pull requests under the repository's workflow permissions. If the formula pull request displays an approval banner, a maintainer must select **Approve workflows to run**. Require the **Tap version** check with **Require branches to be up to date before merging** on `main` so a previously checked pull request cannot restore an older version.

Validate the dotfiles integration in an isolated fresh account and on an existing workstation before retiring its previous installation entry point.
