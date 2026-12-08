use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, Metadata},
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Component as PathComponent, Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{config::Component, source::ComponentSource};

#[derive(Debug, Default)]
pub(crate) struct FilePlan {
    directories: Vec<(PathBuf, Option<u32>)>,
    links: Vec<LinkChange>,
    stale: Vec<(PathBuf, PathBuf)>,
}

#[derive(Debug)]
struct LinkChange {
    source: PathBuf,
    target: PathBuf,
    previous_target: Option<PathBuf>,
}

struct LinkRequest {
    source: PathBuf,
    owner: usize,
    optional: bool,
    deferred: bool,
}

pub(crate) fn inspect(
    components: &[&Component],
    root: &Path,
    home: &Path,
    source_roots: &BTreeMap<String, PathBuf>,
    defer_managed: bool,
) -> Result<Vec<FilePlan>> {
    let mut desired_links = BTreeMap::new();
    let mut directories = BTreeMap::new();
    let mut clean_directories = Vec::new();
    for (owner, component) in components.iter().enumerate() {
        for directory in &component.directories {
            let target = under(home, &directory.path, false)?;
            ensure!(
                directories
                    .insert(target.clone(), (owner, directory.mode))
                    .is_none(),
                "directory has multiple declarations: {}",
                target.display()
            );
        }
        let source_base = source_roots
            .get(&component.name)
            .map_or(root, PathBuf::as_path);
        let defer = defer_managed
            && matches!(
                component.source,
                Some(ComponentSource::Git { .. } | ComponentSource::Https { .. })
            );
        for link in &component.links {
            let source = under(source_base, &link.source, true)?;
            let target = under(home, &link.target, false)?;
            add_link(
                &mut desired_links,
                target,
                source,
                owner,
                link.optional,
                defer,
            )?;
        }
        for group in &component.link_children {
            let source = under(source_base, &group.source, true)?;
            let target = under(home, &group.target, true)?;
            let Some(entries) = list_directory(&source)? else {
                ensure!(
                    group.optional,
                    "link source directory does not exist: {}",
                    source.display()
                );
                continue;
            };
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                if !name.to_string_lossy().starts_with('.') {
                    add_link(
                        &mut desired_links,
                        target.join(name),
                        entry.path(),
                        owner,
                        false,
                        false,
                    )?;
                }
            }
        }
        for directory in &component.clean {
            clean_directories.push((owner, under(home, directory, true)?));
        }
    }

    let mut plans: Vec<_> = components.iter().map(|_| FilePlan::default()).collect();
    for (target, link) in &desired_links {
        check_planned_ancestors(&desired_links, target)?;
        ensure!(
            !directories.contains_key(target),
            "both a directory and a link target {}",
            target.display()
        );
        check_ancestors(home, target)?;

        let (unchanged, previous_target) = match metadata(target)? {
            Some(_) if same_destination(target, &link.source)? => (true, None),
            Some(_) => {
                let previous = managed_link(root, target)?.with_context(|| {
                    format!(
                        "destination conflicts with the configured link: {}",
                        target.display()
                    )
                })?;
                (false, Some(previous))
            }
            None => (false, None),
        };
        if !link.deferred && !exists(&link.source)? {
            ensure!(
                link.optional,
                "link source does not exist: {}",
                link.source.display()
            );
            continue;
        }
        if !unchanged {
            plans
                .get_mut(link.owner)
                .context("missing component file plan")?
                .links
                .push(LinkChange {
                    source: link.source.clone(),
                    target: target.clone(),
                    previous_target,
                });
        }
    }

    for (directory, (owner, mode)) in directories {
        check_planned_ancestors(&desired_links, &directory)?;
        check_ancestors(home, &directory)?;
        if let Some(existing) = metadata(&directory)? {
            ensure!(
                existing.is_dir(),
                "destination is not a directory: {}",
                directory.display()
            );
        } else {
            plans
                .get_mut(owner)
                .context("missing component file plan")?
                .directories
                .push((directory, mode));
        }
    }

    let mut scheduled_cleanup = BTreeSet::new();
    for (owner, directory) in clean_directories {
        if directory != home {
            check_planned_ancestors(&desired_links, &directory)?;
            ensure!(
                !desired_links.contains_key(&directory),
                "cleanup would enter a planned link: {}",
                directory.display()
            );
            check_ancestors(home, &directory)?;
            if let Some(existing) = metadata(&directory)? {
                ensure!(
                    existing.is_dir(),
                    "cleanup target is not a real directory: {}",
                    directory.display()
                );
            }
        }
        if let Some(entries) = list_directory(&directory)? {
            for entry in entries {
                let entry = entry?;
                let path = entry.path();
                if entry.file_type()?.is_symlink()
                    && !desired_links.contains_key(&path)
                    && scheduled_cleanup.insert(path.clone())
                    && let Some(raw_target) = stale_target(root, &path)?
                {
                    plans
                        .get_mut(owner)
                        .context("missing component file plan")?
                        .stale
                        .push((path, raw_target));
                }
            }
        }
    }

    for plan in &mut plans {
        plan.directories
            .sort_by_key(|(path, _)| path.components().count());
        plan.stale.sort();
    }
    Ok(plans)
}

impl FilePlan {
    pub(crate) fn describe(&self) {
        for (target, _) in &self.directories {
            println!("  create directory {}", target.display());
        }
        for link in &self.links {
            let action = if link.previous_target.is_some() {
                "relink"
            } else {
                "link"
            };
            println!(
                "  {action} {} -> {}",
                link.target.display(),
                link.source.display()
            );
        }
        for (target, _) in &self.stale {
            println!("  remove stale link {}", target.display());
        }
    }

    pub(crate) fn apply(&self, root: &Path, home: &Path) -> Result<()> {
        for (target, mode) in &self.directories {
            create_directory(home, target, *mode)?;
        }
        for link in &self.links {
            link.apply(root, home)?;
        }
        for (target, original_link) in &self.stale {
            check_ancestors(home, target)?;
            if stale_target(root, target)?.as_ref() == Some(original_link) {
                fs::remove_file(target)
                    .with_context(|| format!("remove stale link {}", target.display()))?;
            }
        }
        Ok(())
    }
}

impl LinkChange {
    fn apply(&self, root: &Path, home: &Path) -> Result<()> {
        let parent = self.target.parent().context("missing link parent")?;
        create_directory(home, parent, None)?;
        ensure!(
            exists(&self.source)?,
            "link source vanished: {}",
            self.source.display()
        );
        if same_destination(&self.target, &self.source)? {
            return Ok(());
        }
        if let Some(previous) = &self.previous_target {
            let temporary = tempfile::Builder::new()
                .prefix(".kornik-link-")
                .tempdir_in(parent)?;
            let staged = temporary.path().join("link");
            symlink(&self.source, &staged)?;
            ensure!(
                managed_link(root, &self.target)?.as_ref() == Some(previous),
                "link destination changed after preflight: {}",
                self.target.display()
            );
            fs::rename(staged, &self.target)
                .with_context(|| format!("replace {}", self.target.display()))?;
        } else {
            symlink(&self.source, &self.target)
                .with_context(|| format!("link {}", self.target.display()))?;
        }
        Ok(())
    }
}

fn add_link(
    links: &mut BTreeMap<PathBuf, LinkRequest>,
    target: PathBuf,
    source: PathBuf,
    owner: usize,
    optional: bool,
    deferred: bool,
) -> Result<()> {
    ensure!(
        links
            .insert(
                target.clone(),
                LinkRequest {
                    source,
                    owner,
                    optional,
                    deferred,
                }
            )
            .is_none(),
        "link has multiple declarations: {}",
        target.display()
    );
    Ok(())
}

pub(crate) fn under(base: &Path, path: &Path, allow_base: bool) -> Result<PathBuf> {
    let mut result = base.to_owned();
    for component in path.components() {
        match component {
            PathComponent::CurDir => {}
            PathComponent::Normal(name) => result.push(name),
            _ => bail!(
                "expected a path relative to {}: {}",
                base.display(),
                path.display()
            ),
        }
    }
    ensure!(
        allow_base || result != base,
        "target must be below {}",
        base.display()
    );
    Ok(result)
}

fn check_planned_ancestors(links: &BTreeMap<PathBuf, LinkRequest>, target: &Path) -> Result<()> {
    for ancestor in target.ancestors().skip(1) {
        ensure!(
            !links.contains_key(ancestor),
            "destination {} would traverse a planned link {}",
            target.display(),
            ancestor.display()
        );
    }
    Ok(())
}

fn check_ancestors(home: &Path, path: &Path) -> Result<()> {
    let mut ancestors: Vec<_> = path
        .ancestors()
        .skip(1)
        .take_while(|ancestor| *ancestor != home)
        .collect();
    ancestors.reverse();
    for ancestor in ancestors {
        if let Some(existing) = metadata(ancestor)? {
            ensure!(
                existing.is_dir(),
                "unsafe destination ancestor {}",
                ancestor.display()
            );
        }
    }
    Ok(())
}

fn create_directory(home: &Path, path: &Path, mode: Option<u32>) -> Result<()> {
    if path == home {
        return Ok(());
    }
    let missing: Vec<_> = path
        .ancestors()
        .take_while(|ancestor| *ancestor != home)
        .collect();
    for directory in missing.into_iter().rev() {
        if let Some(existing) = metadata(directory)? {
            ensure!(
                existing.is_dir(),
                "destination is not a directory: {}",
                directory.display()
            );
            continue;
        }
        let desired_mode = if directory == path { mode } else { None };
        let mut builder = fs::DirBuilder::new();
        if let Some(mode) = desired_mode {
            builder.mode(mode);
        }
        builder
            .create(directory)
            .with_context(|| format!("create directory {}", directory.display()))?;
        if let Some(mode) = desired_mode {
            fs::set_permissions(directory, fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

fn exists(path: &Path) -> Result<bool> {
    path.try_exists()
        .with_context(|| format!("inspect {}", path.display()))
}

fn list_directory(path: &Path) -> Result<Option<fs::ReadDir>> {
    match fs::read_dir(path) {
        Ok(entries) => Ok(Some(entries)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("list {}", path.display())),
    }
}

fn same_destination(link: &Path, expected: &Path) -> Result<bool> {
    if !metadata(link)?.is_some_and(|metadata| metadata.file_type().is_symlink()) {
        return Ok(false);
    }
    let actual = link
        .parent()
        .context("missing link parent")?
        .join(fs::read_link(link)?);
    Ok(actual == expected
        || fs::canonicalize(actual)
            .ok()
            .zip(fs::canonicalize(expected).ok())
            .is_some_and(|(actual, expected)| actual == expected))
}

fn stale_target(root: &Path, link: &Path) -> Result<Option<PathBuf>> {
    match fs::metadata(link) {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            managed_link(root, link)
        }
        _ => Ok(None),
    }
}

fn managed_link(root: &Path, link: &Path) -> Result<Option<PathBuf>> {
    if !metadata(link)?.is_some_and(|metadata| metadata.file_type().is_symlink()) {
        return Ok(None);
    }
    let original = fs::read_link(link)?;
    let target = link
        .parent()
        .context("missing link parent")?
        .join(&original);
    // Resolve the existing part before checking ownership, including directory symlinks.
    let mut missing = PathBuf::new();
    for ancestor in target.ancestors() {
        if let Ok(existing) = ancestor.canonicalize() {
            let mut resolved = existing;
            for part in missing.components() {
                match part {
                    PathComponent::ParentDir => {
                        resolved.pop();
                    }
                    PathComponent::Normal(name) => resolved.push(name),
                    _ => {}
                }
            }
            return Ok(resolved.starts_with(root).then_some(original));
        }
        if metadata(ancestor)?.is_some() {
            return Ok(None);
        }
        let tail = ancestor
            .components()
            .next_back()
            .context("missing link target path component")?
            .as_os_str();
        missing = PathBuf::from(tail).join(missing);
    }
    Ok(None)
}
