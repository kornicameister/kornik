use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::{
    git_sources::GitSource, layers::ProfileLayers, profile::valid_name, source::ComponentSource,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Configuration {
    pub(crate) profile: Option<Profile>,
    #[serde(default)]
    pub(crate) components: Vec<Component>,
    #[serde(default)]
    pub(crate) profiles: ProfileLayers,
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "ProfileInput")]
pub(crate) enum Profile {
    Command(CommandSpec),
    Dotfiles,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileInput {
    command: Option<CommandSpec>,
    kind: Option<ProfileKind>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ProfileKind {
    Dotfiles,
}

impl TryFrom<ProfileInput> for Profile {
    type Error = &'static str;

    fn try_from(input: ProfileInput) -> std::result::Result<Self, Self::Error> {
        match (input.command, input.kind) {
            (Some(command), None) => Ok(Self::Command(command)),
            (None, Some(ProfileKind::Dotfiles)) => Ok(Self::Dotfiles),
            (Some(_), Some(_)) | (None, None) => {
                Err("configure either profile.kind or profile.command")
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(crate) struct CommandSpec {
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
}

impl TryFrom<Vec<String>> for CommandSpec {
    type Error = &'static str;

    fn try_from(command: Vec<String>) -> std::result::Result<Self, Self::Error> {
        let mut arguments = command.into_iter();
        let program = arguments
            .next()
            .filter(|program| !program.is_empty())
            .ok_or("command needs an executable")?;
        Ok(Self {
            program,
            arguments: arguments.collect(),
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Component {
    pub(crate) name: String,
    pub(crate) platform: Option<Platform>,
    pub(crate) requires_profile: bool,
    pub(crate) sync_profile_registry: bool,
    pub(crate) prepare: Vec<CommandSpec>,
    pub(crate) apply: Vec<CommandSpec>,
    pub(crate) upgrade: Vec<CommandSpec>,
    pub(crate) sources: Vec<PathBuf>,
    pub(crate) source: Option<ComponentSource>,
    pub(crate) checkout: Option<PathBuf>,
    pub(crate) verify: Vec<CommandSpec>,
    pub(crate) directories: Vec<Directory>,
    pub(crate) links: Vec<Link>,
    pub(crate) link_children: Vec<Link>,
    pub(crate) clean: Vec<PathBuf>,
    pub(crate) tools: Vec<Toolchain>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Platform {
    Any,
    Macos,
    Linux,
}

impl Component {
    pub(crate) fn git_source(&self) -> Option<&str> {
        match self.source {
            Some(ComponentSource::Git { .. }) => Some(&self.name),
            _ => None,
        }
    }

    pub(crate) fn git_definition(&self) -> Option<GitSource> {
        let Some(ComponentSource::Git { url, branch }) = &self.source else {
            return None;
        };
        Some(GitSource {
            url: url.clone(),
            branch: branch.clone(),
            checkout: self.checkout.clone(),
        })
    }

    pub(crate) fn supported(&self) -> bool {
        match self.platform {
            None | Some(Platform::Any) => true,
            Some(Platform::Macos) => cfg!(target_os = "macos"),
            Some(Platform::Linux) => cfg!(target_os = "linux"),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Directory {
    pub(crate) path: PathBuf,
    pub(crate) mode: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    pub(crate) source: PathBuf,
    pub(crate) target: PathBuf,
    #[serde(default)]
    pub(crate) optional: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Toolchain {
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) plugin: Option<String>,
}

impl Configuration {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("read configuration {}", path.display()))?;
        let config: Self = toml::from_str(&contents)
            .with_context(|| format!("parse configuration {}", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let mut names = BTreeSet::new();
        for component in &self.components {
            ensure!(
                !component.name.is_empty() && !component.name.starts_with('-'),
                "invalid component name {:?}",
                component.name
            );
            ensure!(
                names.insert(&component.name),
                "duplicate component {}",
                component.name
            );
            match &component.source {
                Some(ComponentSource::Git { .. }) => {
                    let source = component.git_definition().context("missing Git source")?;
                    ensure!(
                        valid_name(&component.name),
                        "invalid managed component name {}",
                        component.name
                    );
                    source.validate(&component.name)?;
                    ensure!(
                        component.link_children.is_empty(),
                        "use explicit links for Git component {}",
                        component.name
                    );
                }
                Some(ComponentSource::Https { .. }) => ensure!(
                    component.link_children.is_empty()
                        && component
                            .links
                            .iter()
                            .all(|link| link.source == Path::new(".")),
                    "HTTPS source in {} is a single file; link it with source = \".\"",
                    component.name
                ),
                Some(ComponentSource::Local(_)) | None => {}
            }
            if component.git_source().is_none() {
                ensure!(
                    component.verify.is_empty() && component.checkout.is_none(),
                    "verify and checkout require a Git source in {}",
                    component.name
                );
            }
            for tool in &component.tools {
                ensure!(
                    valid_argument(&tool.name) && valid_argument(&tool.version),
                    "invalid asdf tool name or version in {}",
                    component.name
                );
                ensure!(
                    tool.plugin.as_deref().is_none_or(valid_argument),
                    "invalid asdf plugin source for {}",
                    tool.name
                );
            }
            for directory in &component.directories {
                if let Some(mode) = directory.mode {
                    ensure!(
                        mode <= 0o777,
                        "invalid mode for {}",
                        directory.path.display()
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) fn select<'config>(
        &'config self,
        names: &BTreeSet<String>,
    ) -> Result<Vec<&'config Component>> {
        for name in names {
            let component = self
                .components
                .iter()
                .find(|component| component.name == *name)
                .with_context(|| format!("unknown component {name}"))?;
            ensure!(
                component.supported(),
                "component {name} is unavailable on this platform"
            );
        }
        Ok(self
            .components
            .iter()
            .filter(|component| {
                component.supported() && (names.is_empty() || names.contains(&component.name))
            })
            .collect())
    }
}

fn valid_argument(argument: &str) -> bool {
    !argument.is_empty()
        && !argument.starts_with('-')
        && !argument.bytes().any(|byte| byte.is_ascii_whitespace())
}
