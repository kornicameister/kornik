use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::{
    config::{CommandSpec, Component, Directory, Link, Platform, Toolchain},
    profile::valid_name,
    source::ComponentSource,
};

pub(crate) type ProfileLayers = BTreeMap<String, Layer>;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Layer {
    extends: Option<Vec<String>>,
    components: Vec<ComponentOverride>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentOverride {
    name: String,
    platform: Option<Platform>,
    requires_profile: Option<bool>,
    sync_profile_registry: Option<bool>,
    prepare: Option<Vec<CommandSpec>>,
    apply: Option<Vec<CommandSpec>>,
    upgrade: Option<Vec<CommandSpec>>,
    sources: Option<Vec<PathBuf>>,
    source: Option<ComponentSource>,
    checkout: Option<PathBuf>,
    verify: Option<Vec<CommandSpec>>,
    directories: Option<Vec<Directory>>,
    links: Option<Vec<Link>>,
    link_children: Option<Vec<Link>>,
    clean: Option<Vec<PathBuf>>,
    tools: Option<Vec<Toolchain>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PrivateLayers {
    profiles: ProfileLayers,
}

#[derive(Debug)]
pub(crate) struct Layers(ProfileLayers);

impl Layers {
    pub(crate) fn read(root: &Path, mut shared: ProfileLayers) -> Result<Self> {
        for (name, private) in read_private(root)? {
            let layer = shared.entry(name).or_default();
            if private.extends.is_some() {
                layer.extends = private.extends;
            }
            layer.components.extend(private.components);
        }
        let layers = Self(shared);
        // Reject malformed graphs independently of the currently registered machine.
        let mut applied = BTreeSet::new();
        let mut active = Vec::new();
        let mut resolved = Vec::new();
        for name in layers.0.keys() {
            ensure!(valid_name(name), "invalid profile layer name {name:?}");
            layers.resolve(name, &mut active, &mut applied, &mut resolved)?;
        }
        Ok(layers)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn apply(mut self, name: &str, components: &mut Vec<Component>) -> Result<()> {
        if !self.0.contains_key(name) {
            return Ok(());
        }
        let mut active = Vec::new();
        let mut applied = BTreeSet::new();
        let mut resolved = Vec::new();
        self.resolve(name, &mut active, &mut applied, &mut resolved)?;
        for name in resolved {
            let layer = self
                .0
                .remove(&name)
                .context("resolved profile layer is missing")?;
            for patch in layer.components {
                if let Some(component) = components
                    .iter_mut()
                    .find(|component| component.name == patch.name)
                {
                    patch.merge(component);
                } else {
                    let mut component = Component {
                        name: patch.name.clone(),
                        ..Component::default()
                    };
                    patch.merge(&mut component);
                    components.push(component);
                }
            }
        }
        Ok(())
    }

    fn resolve(
        &self,
        name: &str,
        active: &mut Vec<String>,
        applied: &mut BTreeSet<String>,
        resolved: &mut Vec<String>,
    ) -> Result<()> {
        if applied.contains(name) {
            return Ok(());
        }
        ensure!(
            !active.iter().any(|ancestor| ancestor == name),
            "profile cycle: {} -> {name}",
            active.join(" -> ")
        );
        let layer = self
            .0
            .get(name)
            .with_context(|| format!("unknown profile layer {name}"))?;
        active.push(name.to_owned());
        for parent in layer.extends.iter().flatten() {
            self.resolve(parent, active, applied, resolved)?;
        }
        active.pop();
        applied.insert(name.to_owned());
        resolved.push(name.to_owned());
        Ok(())
    }
}

impl ComponentOverride {
    fn merge(self, component: &mut Component) {
        if self.platform.is_some() {
            component.platform = self.platform;
        }
        if let Some(requires_profile) = self.requires_profile {
            component.requires_profile = requires_profile;
        }
        if let Some(sync_profile_registry) = self.sync_profile_registry {
            component.sync_profile_registry = sync_profile_registry;
        }
        replace(&mut component.prepare, self.prepare);
        replace(&mut component.apply, self.apply);
        replace(&mut component.upgrade, self.upgrade);
        replace(&mut component.sources, self.sources);
        if let Some(source) = self.source {
            if !matches!(source, ComponentSource::Git { .. }) {
                component.checkout = None;
                component.verify.clear();
            }
            component.source = Some(source);
        }
        if self.checkout.is_some() {
            component.checkout = self.checkout;
        }
        replace(&mut component.verify, self.verify);
        replace(&mut component.clean, self.clean);
        merge_entries(&mut component.directories, self.directories, |directory| {
            directory.path.clone()
        });
        merge_entries(&mut component.links, self.links, |link| link.target.clone());
        merge_entries(&mut component.link_children, self.link_children, |group| {
            group.target.clone()
        });
        merge_entries(&mut component.tools, self.tools, |tool| tool.name.clone());
    }
}

fn replace<T>(base: &mut Vec<T>, override_value: Option<Vec<T>>) {
    if let Some(override_value) = override_value {
        *base = override_value;
    }
}

fn merge_entries<T, K: Eq>(base: &mut Vec<T>, entries: Option<Vec<T>>, key: impl Fn(&T) -> K) {
    let Some(entries) = entries else {
        return;
    };
    if entries.is_empty() {
        base.clear();
    }
    for entry in entries {
        let identity = key(&entry);
        if let Some(existing) = base.iter_mut().find(|existing| key(existing) == identity) {
            *existing = entry;
        } else {
            base.push(entry);
        }
    }
}

fn read_private(root: &Path) -> Result<ProfileLayers> {
    let override_path = env::var_os("KORNIK_PROFILES_FILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let (path, required) = match override_path {
        Some(path) => (path, true),
        None => {
            let checkout = root.join("profiles/kornik.toml");
            match checkout.symlink_metadata() {
                Ok(_) => (checkout, true),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    let config_home = env::var_os("XDG_CONFIG_HOME")
                        .filter(|value| !value.is_empty())
                        .map(PathBuf::from)
                        .or_else(|| {
                            env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))
                        });
                    let Some(config_home) = config_home else {
                        return Ok(ProfileLayers::new());
                    };
                    (config_home.join("kornik/profiles.toml"), false)
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("inspect {}", checkout.display()));
                }
            }
        }
    };
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error)
            if !required
                && error.kind() == ErrorKind::NotFound
                && path
                    .symlink_metadata()
                    .is_err_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            return Ok(ProfileLayers::new());
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("read private profile layers {}", path.display()));
        }
    };
    let config: PrivateLayers = toml::from_str(&contents)
        .with_context(|| format!("parse private profile layers {}", path.display()))?;
    Ok(config.profiles)
}
