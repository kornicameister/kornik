# Kornik

Kornik is a personal dotfiles manager. It reads workstation configuration, shows the intended changes, and applies the selected components. The dotfiles repository owns the actual workstation configuration. Kornik owns configuration resolution, planning, and execution.

## Design

- Use the existing dotfiles installer and its Dotbot configuration as a reference for behavior. Implement file planning, directories, symlinks, conflict checks, and safe cleanup in Rust. Keep tools such as Git, Homebrew, Neovim, Fish, and asdf at the boundary where they perform their own work.
- Resolve profiles from general to specific. The last layer that defines a setting wins. Use synthetic profiles in this repository. Keep real mappings, machine fingerprints, credentials, personal Brewfiles, and applied state local or private.
- Keep `plan` read-only. Report filesystem conflicts before writes and preserve existing data when a destination conflicts. Synchronize clean Git checkouts using fast-forward updates.
- Build with the stable Rust version in `.tool-versions`. Use asdf for development toolchain selection. Ship native binaries that run independently of Rust and asdf.

## Documentation and verification

- Update [profile documentation](docs/profiles.md) in the same change as profile schema or merge behavior. Include examples that show the effective configuration and document validation errors users need to act on.
- Keep README commands, release assets, bootstrap instructions, and Homebrew formula behavior aligned. Document setup parity using evidence from the checked configuration, and keep known gaps visible.
- Exercise public commands with temporary homes, synthetic profiles, and disposable Git repositories. Verify upgrades and failed installs preserve existing state. Use macOS CI for native binaries and test fresh and existing workstation behavior before replacing the legacy installer.
