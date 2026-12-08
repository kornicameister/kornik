# Kornik

Kornik is a personal dotfiles manager. It reads workstation configuration, previews the changes, and applies the components you select. The dotfiles repository holds the configuration. Kornik provides a native executable for macOS.

## Install

After the first release, download its standalone `install.sh` from [GitHub Releases](https://github.com/kornicameister/kornik/releases). Pass the desired release version to the script. It selects the Mac architecture, checks the binary's SHA-256, and replaces the previous executable in `~/.local/bin` only after successful verification. To choose another directory, set `KORNIK_INSTALL_DIR`.

The release also publishes the formula to this repository's Homebrew tap. Add these entries to a Brewfile:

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
kornik sync --component sources
kornik upgrade --component homebrew
```

Kornik looks for `kornik.toml` in the current directory and its parents, then in `~/.dotfiles`. Use `--repo DIRECTORY` to select a checkout, or `--config PATH` to select a file. Components run in configuration order. `plan` previews all available components by default. Mutating commands require an explicit `--component` or `--all`.

See the [planned Git source migration](docs/git-sources.md) for Fish and Neovim. See the [profile and component configuration guide](docs/profiles.md) for private layers and merge behavior. An ignored checkout-local `profiles/kornik.toml` can supply private layers without setting environment variables. The native dotfiles provider can read an ignored checkout-local `profiles/profile-map.tsv` and adjacent Brewfiles, with the XDG configuration layout available when the checkout layout is absent. The shared Brewfile belongs beside the local mapping. File targets are relative to the home directory. The plan reports conflicting destinations and refuses to traverse symlink ancestors. Kornik can re-point links already managed by the same checkout. Cleanup only removes dangling links back into the configuration checkout from explicitly listed directories. Git sources must be clean and have an upstream to sync.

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
bash tests/bootstrap.sh "$PWD/install.sh" "$PWD/target/release/kornik"
bash tests/formula.sh "$PWD/scripts/generate-formula.sh"
```

CI builds and tests the native executable on Apple Silicon and Intel macOS runners. When the version tag matches the executable, the release job publishes the binaries and checksums, then updates `Formula/kornik.rb` on the default branch. The release workflow needs write access to that branch. The generator verifies each downloaded artifact against its adjacent checksum before using the digest in the formula.

Validate the dotfiles integration in an isolated fresh account and on an existing workstation before retiring its previous installation entry point.
