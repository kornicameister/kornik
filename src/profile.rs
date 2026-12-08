use std::{
    env,
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub(crate) struct DotfilesProfile {
    pub(crate) name: String,
    base: PathBuf,
    manifest: PathBuf,
    state: PathBuf,
}

impl DotfilesProfile {
    pub(crate) fn read(root: &Path) -> Result<Self> {
        let layout = DotfilesLayout::read(root)?;
        let name = layout.registered_name()?;
        let (default_base, profiles) = match layout.registry()? {
            Some(registry) => (registry.join("common/Brewfile"), registry),
            None => (layout.config.join("Brewfile"), layout.profiles),
        };
        let base = env_path("DOTFILES_BREW_BASE").unwrap_or(default_base);
        let manifest = env_path("DOTFILES_BREW_PROFILES")
            .unwrap_or(profiles)
            .join(&name)
            .join("Brewfile");
        check_manifest(&base, "Base", "DOTFILES_BREW_BASE")?;
        check_manifest(&manifest, "Profile", "DOTFILES_BREW_PROFILES")?;
        let state = env_path("XDG_STATE_HOME")
            .unwrap_or_else(|| layout.home.join(".local/state"))
            .join("dotfiles/homebrew.tsv");
        Ok(Self {
            name,
            base,
            manifest,
            state,
        })
    }

    pub(crate) fn registered_name(root: &Path) -> Result<String> {
        DotfilesLayout::read(root)?.registered_name()
    }

    pub(crate) fn registry(root: &Path) -> Result<PathBuf> {
        let layout = DotfilesLayout::read(root)?;
        layout.registry()?.with_context(|| {
            format!(
                "configure the Homebrew registry checkout in {}",
                layout.config.join("homebrew-registry").display()
            )
        })
    }

    pub(crate) fn describe(&self, include_state: bool) -> Result<()> {
        println!(
            "profile\t{}\nbase_brewfile\t{}\nprofile_brewfile\t{}",
            self.name,
            self.base.display(),
            self.manifest.display()
        );
        if include_state {
            let contents = match fs::read_to_string(&self.state) {
                Ok(contents) => contents,
                Err(error) if error.kind() == ErrorKind::NotFound => "none\tnone".to_owned(),
                Err(error) => {
                    return Err(error).with_context(|| format!("read {}", self.state.display()));
                }
            };
            let (last_profile, revision) = contents
                .trim_end_matches('\n')
                .split_once('\t')
                .filter(|(profile, revision)| {
                    valid_name(profile) && (valid_hash(revision) || *revision == "none")
                })
                .with_context(|| format!("Invalid state in {}.", self.state.display()))?;
            println!("last_success_profile\t{last_profile}\nlast_success_revision\t{revision}");
        }
        Ok(())
    }
}

struct DotfilesLayout {
    home: PathBuf,
    config: PathBuf,
    profiles: PathBuf,
}

impl DotfilesLayout {
    fn read(root: &Path) -> Result<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME is unset")?;
        let config = env_path("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home.join(".config"))
            .join("dotfiles");
        let checkout_profiles = root.join("profiles");
        let checkout_map = checkout_profiles.join("profile-map.tsv");
        let (config, profiles) = if entry_exists(&checkout_map)? {
            (checkout_profiles.clone(), checkout_profiles)
        } else {
            let profiles = config.join("profiles");
            (config, profiles)
        };
        Ok(Self {
            home,
            config,
            profiles,
        })
    }

    fn registry(&self) -> Result<Option<PathBuf>> {
        let config = self.config.join("homebrew-registry");
        if !entry_exists(&config)? {
            return Ok(None);
        }
        ensure!(
            config.is_file(),
            "Homebrew registry configuration must be a readable file at {}",
            config.display()
        );
        let contents =
            fs::read_to_string(&config).with_context(|| format!("read {}", config.display()))?;
        let path = contents.trim_end_matches('\n');
        let registry = PathBuf::from(path);
        ensure!(
            registry.is_absolute() && !path.contains(['\n', '\0']) && registry.is_dir(),
            "Put one absolute path to the Homebrew registry checkout in {}.",
            config.display()
        );
        Ok(Some(registry))
    }

    fn registered_name(&self) -> Result<String> {
        let map =
            env_path("DOTFILES_PROFILE_MAP").unwrap_or_else(|| self.config.join("profile-map.tsv"));
        let fingerprint = workstation_fingerprint()?;
        let mut selected = None;
        let contents = fs::read_to_string(&map).with_context(|| {
            format!("Unregistered workstation. Create a readable {} and register the output of dotfiles-profile fingerprint.", map.display())
        })?;
        for line in contents.split('\n') {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, name) = line
                .split_once('\t')
                .filter(|(key, name)| valid_hash(key) && valid_name(name))
                .with_context(|| {
                    format!(
                        "Invalid row in {}. Use a lowercase SHA-256, a tab, and a profile name.",
                        map.display()
                    )
                })?;
            if key == fingerprint {
                ensure!(
                    selected.replace(name).is_none(),
                    "Workstation has multiple registrations in {}.",
                    map.display()
                );
            }
        }
        let name = selected.with_context(|| {
            format!(
                "Unregistered workstation. Add the output of dotfiles-profile fingerprint to {}.",
                map.display()
            )
        })?;

        Ok(name.to_owned())
    }
}

fn workstation_fingerprint() -> Result<String> {
    ensure!(
        cfg!(target_os = "macos"),
        "Workstation fingerprints require macOS"
    );
    let output = Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .context("run ioreg to read IOPlatformUUID")?;
    ensure!(
        output.status.success(),
        "ioreg failed with {}",
        output.status
    );
    let output = String::from_utf8_lossy(&output.stdout);
    let mut uuids = output.lines().filter_map(|line| {
        let mut fields = line.split('"');
        (fields.nth(1)? == "IOPlatformUUID")
            .then(|| fields.nth(1))
            .flatten()
    });
    let uuid = uuids
        .next()
        .context("Could not read IOPlatformUUID from ioreg")?;
    ensure!(
        uuids.next().is_none() && valid_uuid(uuid),
        "Could not read a unique IOPlatformUUID from ioreg"
    );
    Ok(format!(
        "{:x}",
        Sha256::digest(uuid.to_ascii_uppercase().as_bytes())
    ))
}

fn entry_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn valid_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn check_manifest(path: &Path, label: &str, variable: &str) -> Result<()> {
    ensure!(
        path.is_file() && File::open(path).is_ok(),
        "{label} Brewfile is missing or unreadable at {}. Restore it or set {variable}.",
        path.display()
    );
    Ok(())
}
