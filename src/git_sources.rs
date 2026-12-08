use std::{
    collections::BTreeMap,
    env,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::symlink,
    path::{Component as PathComponent, Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};

use crate::{config::Component, ensure_clean, files, git, git_output, profile::valid_name};

#[derive(Debug)]
pub(crate) struct GitSource {
    pub(crate) url: String,
    pub(crate) branch: String,
    pub(crate) checkout: Option<PathBuf>,
}

impl GitSource {
    pub(crate) fn validate(&self, name: &str) -> Result<()> {
        ensure!(valid_name(name), "invalid Git source name {name:?}");
        ensure!(
            !self.url.trim().is_empty() && !self.url.starts_with('-'),
            "invalid URL for Git source {name}"
        );
        ensure!(
            !self.branch.is_empty() && !self.branch.starts_with('-'),
            "invalid branch for Git source {name}"
        );
        Ok(())
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    pins: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalCheckouts {
    checkouts: BTreeMap<String, PathBuf>,
}

#[derive(Debug)]
pub(crate) struct GitSources<'config> {
    state: PathBuf,
    lockfile: PathBuf,
    sources: BTreeMap<String, Source<'config>>,
    pub(crate) checkouts: BTreeMap<String, PathBuf>,
}

#[derive(Debug)]
struct Source<'config> {
    name: &'config str,
    config: &'config GitSource,
    checkout: PathBuf,
    state: PathBuf,
    owner: String,
    configuration_root: PathBuf,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    checkout: PathBuf,
    staging: PathBuf,
    previous: Option<String>,
    old_pin: String,
    new_pin: String,
}

pub(crate) struct SourceSession<'sources, 'config> {
    sources: &'sources GitSources<'config>,
    pins: Pins,
    _guard: File,
}

impl<'config> GitSources<'config> {
    pub(crate) fn resolve(
        configs: &'config BTreeMap<String, GitSource>,
        root: &Path,
        home: &Path,
    ) -> Result<Self> {
        let data_home = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        let namespace = hash(root.as_os_str().as_encoded_bytes());
        let state = resolve_parent(&data_home.join("kornik/sources").join(&namespace))?;
        let local = local_checkouts(root, configs)?;
        let mut sources = BTreeMap::new();
        let mut checkouts: BTreeMap<String, PathBuf> = BTreeMap::new();
        for (name, config) in configs {
            let source_state = state.join("state").join(name);
            let checkout = match local.get(name).or(config.checkout.as_ref()) {
                Some(path) => resolve_parent(&home.join(path))?,
                None => state.join("checkouts").join(name),
            };
            ensure!(
                !checkout.starts_with(root)
                    && !root.starts_with(&checkout)
                    && !home.starts_with(&checkout)
                    && !source_state.starts_with(&checkout)
                    && !checkout.starts_with(state.join("state")),
                "unsafe checkout location for Git source {name}: {}",
                checkout.display(),
            );
            for other in checkouts.values() {
                ensure!(
                    !checkout.starts_with(other) && !other.starts_with(&checkout),
                    "overlapping Git source checkout: {}",
                    checkout.display(),
                );
            }
            checkouts.insert(name.clone(), checkout.clone());
            sources.insert(
                name.clone(),
                Source {
                    name,
                    config,
                    checkout,
                    state: source_state,
                    owner: format!("{namespace}/{name}"),
                    configuration_root: root.to_owned(),
                },
            );
        }
        Ok(Self {
            state,
            lockfile: root.join("kornik.lock.toml"),
            sources,
            checkouts,
        })
    }

    pub(crate) fn plan(&self, components: &[&Component]) -> Result<()> {
        if !has_sources(components) {
            return Ok(());
        }
        let pins = self.read_pins()?;
        for source in self.selected(components) {
            let pin = pins.get(source.name)?;
            source.print(pin);
            if source.journal()?.is_some() {
                println!("  interrupted transaction pending recovery");
            } else {
                source.inspect(false)?;
            }
        }
        Ok(())
    }

    pub(crate) fn open(
        &self,
        components: &[&Component],
        adopting: bool,
        recover: bool,
    ) -> Result<Option<SourceSession<'_, 'config>>> {
        if !has_sources(components) {
            return Ok(None);
        }
        let pins = self.read_pins()?;
        for source in self.selected(components) {
            pins.get(source.name)?;
            if source.journal()?.is_some() {
                ensure!(
                    recover,
                    "{}: run apply to recover the interrupted transaction",
                    source.name
                );
            } else {
                source.inspect(adopting)?;
            }
        }

        fs::create_dir_all(&self.state)?;
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.state.join("operation.lock"))?;
        guard
            .try_lock()
            .with_context(|| format!("lock Git sources in {}", self.state.display()))?;
        let pins = self.read_pins()?;
        for source in self.selected(components) {
            if recover {
                source.recover(pins.get(source.name)?)?;
            } else {
                ensure!(
                    source.journal()?.is_none(),
                    "{}: run apply to recover the interrupted transaction",
                    source.name
                );
            }
            source.inspect(adopting)?;
        }
        Ok(Some(SourceSession {
            sources: self,
            pins,
            _guard: guard,
        }))
    }

    fn read_pins(&self) -> Result<Pins> {
        let Some(contents) = read_optional(&self.lockfile)? else {
            return Ok(Pins::default());
        };
        toml::from_str(&contents).with_context(|| format!("parse {}", self.lockfile.display()))
    }

    fn selected<'source>(
        &'source self,
        components: &'source [&Component],
    ) -> impl Iterator<Item = &'source Source<'config>> {
        self.sources.values().filter(|source| {
            components
                .iter()
                .any(|component| component.git_source() == Some(source.name))
        })
    }
}

impl SourceSession<'_, '_> {
    pub(crate) fn sync(&self, components: &[&Component]) -> Result<()> {
        for source in self.sources.selected(components) {
            let pin = self.pins.get(source.name)?;
            let cache = source.cache(pin)?;
            let reference = format!("refs/heads/{}", source.config.branch);
            git_output(&cache, &["check-ref-format", &reference])?;
            source.fetch(
                &cache,
                &source.config.url,
                &format!("+{reference}:refs/kornik/candidate"),
            )?;
            let candidate = revision(&cache, "refs/kornik/candidate")?;
            println!("{}: fetched candidate {candidate}", source.name);
        }
        Ok(())
    }

    pub(crate) fn adopt(&self, components: &[&Component]) -> Result<()> {
        for source in self.sources.selected(components) {
            let pin = self.pins.get(source.name)?;
            let head = source
                .inspect(true)?
                .with_context(|| format!("no checkout to adopt: {}", source.checkout.display()))?;
            ensure!(
                head == pin,
                "{}: checkout must match pin {pin} to adopt",
                source.name
            );
        }
        for source in self.sources.selected(components) {
            let marker = source.checkout.join(".git/kornik-owner");
            if read_optional(&marker)?.is_none() {
                write_atomic(&marker, &source.owner)?;
            }
            println!("{}: adopted {}", source.name, source.checkout.display());
        }
        Ok(())
    }

    pub(crate) fn apply(
        &self,
        components: &[&Component],
        verify: impl Fn(&Component, &Path) -> Result<()>,
    ) -> Result<()> {
        let mut candidates = Vec::new();
        for source in self.sources.selected(components) {
            let pin = self.pins.get(source.name)?;
            let previous = source.inspect(false)?;
            if previous.as_deref() == Some(pin) {
                check_links(components, source.name, &source.checkout)?;
                continue;
            }
            let candidate = source.prepare(pin, previous.as_deref())?;
            check_links(components, source.name, &candidate.path().join("next"))?;
            for component in for_source(components, source.name) {
                verify(component, &candidate.path().join("next"))?;
            }
            candidates.push((source, previous, pin, candidate));
        }
        for (source, previous, pin, candidate) in candidates {
            source.activate(candidate, previous, pin, pin, || Ok(()))?;
        }
        Ok(())
    }

    pub(crate) fn upgrade(
        &mut self,
        components: &[&Component],
        verify: impl Fn(&Component, &Path) -> Result<()>,
        mut activate: impl FnMut(&Component) -> Result<()>,
    ) -> Result<()> {
        let mut candidates = Vec::new();
        for source in self.sources.selected(components) {
            let pin = self.pins.get(source.name)?;
            let head = source.inspect(false)?;
            ensure!(
                head.as_deref() == Some(pin),
                "{}: run apply to check out pin {pin} before upgrade",
                source.name
            );
            let cache = source.cache_path(pin);
            let candidate = revision(&cache, "refs/kornik/candidate").with_context(|| {
                format!("{}: run sync to fetch an upgrade candidate", source.name)
            })?;
            if candidate == pin {
                println!("{}: already at {pin}", source.name);
                continue;
            }

            if !has_commit(&cache, pin)? {
                source.fetch(&cache, path_argument(&source.checkout)?, pin)?;
            }
            let ancestry = git(&cache)
                .args(["merge-base", "--is-ancestor", pin, &candidate])
                .output()
                .context("check candidate ancestry")?;
            ensure!(
                ancestry.status.success(),
                "{}: candidate {candidate} is not a descendant of pin {pin}: {}",
                source.name,
                String::from_utf8_lossy(&ancestry.stderr).trim_end()
            );
            candidates.push((source, pin.to_owned(), candidate));
        }

        let mut staged = Vec::new();
        for (source, pin, candidate) in candidates {
            let directory = source.prepare(&candidate, Some(&pin))?;
            let next = directory.path().join("next");
            check_links(components, source.name, &next)?;
            for component in for_source(components, source.name) {
                verify(component, &next)?;
            }
            staged.push((source, pin, candidate, directory));
        }
        for (source, pin, candidate, directory) in staged {
            let mut updated = self.sources.read_pins()?;
            ensure!(
                updated.get(source.name)? == pin,
                "{}: pin changed during upgrade",
                source.name
            );
            updated
                .pins
                .insert(source.name.to_owned(), candidate.clone());
            let lockfile = &self.sources.lockfile;
            source.activate(directory, Some(pin.clone()), &pin, &candidate, || {
                for component in for_source(components, source.name) {
                    activate(component)?;
                }
                // Reject edits made outside Kornik during candidate verification or activation.
                ensure!(
                    self.sources.read_pins()?.pins == self.pins.pins,
                    "lockfile changed during Git source upgrade"
                );
                write_atomic(lockfile, &toml::to_string(&updated)?)
                    .with_context(|| format!("write {}", lockfile.display()))
            })?;
            self.pins = updated;
        }
        Ok(())
    }
}

impl Pins {
    fn get(&self, name: &str) -> Result<&str> {
        let pin = self.pins.get(name).with_context(|| {
            format!("missing pin for Git source {name}; restore kornik.lock.toml or add its full commit SHA to [pins]")
        })?;
        validate_sha(pin)?;
        Ok(pin)
    }
}

impl Source<'_> {
    fn print(&self, pin: &str) {
        println!(
            "git source {}: pin {pin}, checkout {}",
            self.name,
            self.checkout.display()
        );
    }

    fn inspect(&self, adopting: bool) -> Result<Option<String>> {
        if !present(&self.checkout)? {
            return Ok(None);
        }
        let git_dir = self.checkout.join(".git");
        ensure!(
            self.checkout.symlink_metadata()?.is_dir()
                && git_dir
                    .symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_dir()),
            "checkout collision for {}: expected an independent Git checkout at {}",
            self.name,
            self.checkout.display()
        );
        let checkout = path_argument(&self.checkout)?;
        let worktree = git_text(&self.checkout, &["rev-parse", "--show-toplevel"])?;
        ensure!(
            worktree == checkout,
            "unexpected Git worktree root at {checkout}"
        );
        let origin = git_text(
            &self.checkout,
            &["config", "--local", "--get", "remote.origin.url"],
        )
        .with_context(|| format!("{}: origin differs or is missing", self.name))?;
        ensure!(
            origin == self.config.url,
            "{}: origin differs at {checkout}",
            self.name
        );
        ensure_clean(&self.checkout)?;
        let owner = read_optional(&git_dir.join("kornik-owner"))?;
        match owner {
            Some(owner) => ensure!(
                owner == self.owner,
                "checkout belongs to another Kornik source: {checkout}"
            ),
            None => ensure!(
                adopting,
                "unmanaged checkout at {checkout}; use kornik adopt for {}",
                self.name
            ),
        }
        Ok(Some(revision(&self.checkout, "HEAD")?))
    }

    fn cache_path(&self, pin: &str) -> PathBuf {
        let identity = format!(
            "{}\0{}\0{}",
            self.config.url,
            self.config.branch,
            object_format(pin)
        );
        self.state.join(hash(identity.as_bytes()))
    }

    fn cache(&self, pin: &str) -> Result<PathBuf> {
        let path = self.cache_path(pin);
        if !present(&path)? {
            fs::create_dir_all(&self.state)?;
            let staging = tempfile::tempdir_in(&self.state)?;
            init(staging.path(), pin, true)?;
            fs::rename(staging.path(), &path)?;
        }
        Ok(path)
    }

    fn fetch(&self, checkout: &Path, remote: &str, reference: &str) -> Result<()> {
        git_output(
            checkout,
            &[
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--",
                remote,
                reference,
            ],
        )
        .with_context(|| format!("fetch Git source {}", self.name))?;
        Ok(())
    }

    fn prepare(&self, pin: &str, previous: Option<&str>) -> Result<TempDir> {
        let parent = self.checkout.parent().context("checkout needs a parent")?;
        fs::create_dir_all(parent)?;
        let staging = tempfile::Builder::new()
            .prefix(".kornik-source-")
            .tempdir_in(parent)?;
        let next = staging.path().join("next");
        if previous.is_some() {
            copy_directory(&self.checkout, &next, false)?;
            ensure!(
                git_text(&next, &["rev-parse", "--show-toplevel"])? == path_argument(&next)?,
                "{}: Git worktree settings cannot be moved into staging",
                self.name
            );
        } else {
            fs::create_dir(&next)?;
            init(&next, pin, false)?;
            git_output(&next, &["remote", "add", "origin", &self.config.url])?;
        }

        if !has_commit(&next, pin)? {
            let cache = self.cache(pin)?;
            if !has_commit(&cache, pin)? {
                self.fetch(
                    &cache,
                    &self.config.url,
                    &format!("{pin}:refs/kornik/pins/{pin}"),
                )?;
            }
            self.fetch(&next, path_argument(&cache)?, pin)?;
        }
        git_output(
            &next,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "checkout",
                "--detach",
                "--no-overwrite-ignore",
                pin,
            ],
        )?;
        write_atomic(&next.join(".git/kornik-owner"), &self.owner)?;
        ensure_clean(&next)?;
        ensure!(
            revision(&next, "HEAD")? == pin,
            "{}: staged checkout differs from pin {pin}",
            self.name
        );
        Ok(staging)
    }

    fn activate(
        &self,
        staging: TempDir,
        previous: Option<String>,
        old_pin: &str,
        new_pin: &str,
        commit: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let next = staging.path().join("next");
        ensure!(
            revision(&next, "HEAD")? == new_pin,
            "verification changed the staged revision"
        );
        ensure_clean(&next)?;
        ensure!(
            self.inspect(false)? == previous,
            "{}: checkout changed during verification",
            self.name
        );
        let journal = Journal {
            checkout: self.checkout.clone(),
            staging: staging.path().to_owned(),
            previous,
            old_pin: old_pin.to_owned(),
            new_pin: new_pin.to_owned(),
        };
        fs::create_dir_all(&self.state)?;
        let journal_path = self.state.join("transaction.toml");
        let contents = toml::to_string(&journal)?;
        write_atomic(&journal_path, &contents)?;
        let staging = staging.keep();
        File::open(&self.state)?.sync_all()?;

        let activation = || -> Result<()> {
            if journal.previous.is_some() {
                fs::rename(&self.checkout, staging.join("previous"))?;
            }
            fs::rename(staging.join("next"), &self.checkout)?;
            self.sync_directories(&staging)?;
            commit()
        };
        if let Err(error) = activation() {
            if let Err(recovery) = self.finish(&journal, false) {
                return Err(error.context(format!(
                    "rollback failed; recover from {}: {recovery:#}",
                    journal_path.display()
                )));
            }
            return Err(error).with_context(|| format!("activate Git source {}", self.name));
        }
        self.finish(&journal, true)?;
        println!("{}: checked out {new_pin}", self.name);
        Ok(())
    }

    fn journal(&self) -> Result<Option<Journal>> {
        let path = self.state.join("transaction.toml");
        read_optional(&path)?
            .map(|contents| {
                toml::from_str(&contents).with_context(|| format!("parse {}", path.display()))
            })
            .transpose()
    }

    fn recover(&self, pin: &str) -> Result<()> {
        let Some(journal) = self.journal()? else {
            return Ok(());
        };
        ensure!(
            pin == journal.old_pin || pin == journal.new_pin,
            "{}: restore a transaction pin before recovering {}",
            self.name,
            journal.staging.display()
        );
        self.finish(&journal, pin == journal.new_pin)?;
        println!(
            "{}: recovered interrupted Git source transaction",
            self.name
        );
        Ok(())
    }

    fn finish(&self, journal: &Journal, committed: bool) -> Result<()> {
        ensure!(
            journal.checkout == self.checkout
                && journal.staging.parent() == self.checkout.parent()
                && journal
                    .staging
                    .file_name()
                    .is_some_and(|name| name.as_encoded_bytes().starts_with(b".kornik-source-")),
            "{}: transaction checkout location changed; restore its configuration",
            self.name
        );
        let backup = journal.staging.join("previous");
        let next = journal.staging.join("next");
        let head = self.inspect(false)?;
        if committed {
            File::open(&self.configuration_root)?.sync_all()?;
            if head.as_deref() != Some(&journal.new_pin) {
                ensure!(
                    head == journal.previous || head.is_none(),
                    "{}: unexpected checkout during recovery",
                    self.name
                );
                ensure!(
                    revision(&next, "HEAD")? == journal.new_pin,
                    "staged checkout changed during recovery"
                );
                ensure_clean(&next)?;
                if head.is_some() {
                    ensure!(
                        !present(&backup)?,
                        "both previous checkouts exist during recovery"
                    );
                    fs::rename(&self.checkout, &backup)?;
                }
                fs::rename(&next, &self.checkout)?;
            }
        } else if present(&backup)? {
            if let Some(head) = head {
                ensure!(
                    head == journal.new_pin && !present(&next)?,
                    "unexpected checkout during rollback"
                );
                fs::rename(&self.checkout, &next)?;
            }
            fs::rename(&backup, &self.checkout)?;
        } else if journal.previous.is_none() && head.as_deref() == Some(&journal.new_pin) {
            ensure!(!present(&next)?, "unexpected checkout during rollback");
            fs::rename(&self.checkout, &next)?;
        } else {
            ensure!(
                head == journal.previous,
                "missing previous checkout during rollback"
            );
        }
        if present(&journal.staging)? {
            self.sync_directories(&journal.staging)?;
            fs::remove_dir_all(&journal.staging)?;
        }
        fs::remove_file(self.state.join("transaction.toml"))?;
        File::open(&self.state)?.sync_all()?;
        Ok(())
    }

    fn sync_directories(&self, staging: &Path) -> Result<()> {
        File::open(staging)?.sync_all()?;
        File::open(self.checkout.parent().context("checkout needs a parent")?)?.sync_all()?;
        Ok(())
    }
}

fn has_sources(components: &[&Component]) -> bool {
    components
        .iter()
        .any(|component| component.git_source().is_some())
}

fn for_source<'component>(
    components: &'component [&Component],
    name: &'component str,
) -> impl Iterator<Item = &'component Component> {
    components
        .iter()
        .copied()
        .filter(move |component| component.git_source() == Some(name))
}

fn check_links(components: &[&Component], name: &str, checkout: &Path) -> Result<()> {
    for component in for_source(components, name) {
        for link in &component.links {
            let path = files::under(checkout, &link.source, true)?;
            ensure!(
                link.optional || path.try_exists()?,
                "link source does not exist: {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn copy_directory(from: &Path, to: &Path, git_metadata: bool) -> Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let source = entry.path();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_directory(
                &source,
                &target,
                git_metadata || entry.file_name() == ".git",
            )?;
        } else if kind.is_file() {
            fs::copy(&source, &target)?;
        } else if kind.is_symlink() && !git_metadata {
            symlink(fs::read_link(source)?, target)?;
        } else {
            bail!("cannot preserve checkout entry {}", source.display());
        }
    }
    fs::set_permissions(to, from.metadata()?.permissions())?;
    Ok(())
}

fn validate_sha(sha: &str) -> Result<()> {
    ensure!(
        matches!(sha.len(), 40 | 64)
            && sha
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')),
        "expected a full lowercase Git commit SHA: {sha}"
    );
    Ok(())
}

fn object_format(pin: &str) -> &'static str {
    if pin.len() == 64 { "sha256" } else { "sha1" }
}

fn init(path: &Path, pin: &str, bare: bool) -> Result<()> {
    let format = format!("--object-format={}", object_format(pin));
    let mut args = vec!["init", "--quiet", "--template=", &format];
    if bare {
        args.push("--bare");
    }
    git_output(path, &args)?;
    Ok(())
}

fn revision(path: &Path, reference: &str) -> Result<String> {
    let sha = git_text(
        path,
        &["rev-parse", "--verify", &format!("{reference}^{{commit}}")],
    )?;
    validate_sha(&sha)?;
    Ok(sha)
}

fn has_commit(path: &Path, pin: &str) -> Result<bool> {
    let output = git(path)
        .args(["cat-file", "-t", pin])
        .output()
        .with_context(|| format!("inspect Git objects in {}", path.display()))?;
    Ok(output.status.success() && output.stdout == b"commit\n")
}

fn git_text(path: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(git_output(path, args)?)?
        .trim_end_matches('\n')
        .to_owned())
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn path_argument(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("checkout path is not UTF-8: {}", path.display()))
}

fn resolve_parent(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|part| part == PathComponent::ParentDir),
        "expected an absolute path without parent traversal: {}",
        path.display()
    );
    let name = path
        .file_name()
        .context("checkout needs a directory name")?;
    let mut unresolved = vec![name];
    for ancestor in path.ancestors().skip(1) {
        match ancestor.canonicalize() {
            Ok(base) => {
                ensure!(
                    base.is_dir(),
                    "checkout ancestor is not a directory: {}",
                    base.display()
                );
                return Ok(unresolved
                    .into_iter()
                    .rev()
                    .fold(base, |base, name| base.join(name)));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                ensure!(
                    !present(ancestor)?,
                    "checkout ancestor is a broken link: {}",
                    ancestor.display()
                );
                unresolved.push(
                    ancestor
                        .file_name()
                        .context("missing existing checkout ancestor")?,
                );
            }
            Err(error) => {
                return Err(error).with_context(|| format!("resolve {}", ancestor.display()));
            }
        }
    }
    bail!("resolve checkout parent for {}", path.display())
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            metadata.is_file(),
            "expected a regular file: {}",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("inspect {}", path.display())),
    }
    fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("read {}", path.display()))
}

fn write_atomic(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .context("atomic write requires a parent directory")?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    if let Ok(existing) = path.symlink_metadata() {
        ensure!(
            existing.is_file(),
            "expected a regular file: {}",
            path.display()
        );
        temporary
            .as_file()
            .set_permissions(existing.permissions())?;
    }
    temporary.write_all(contents.as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}

fn local_checkouts(
    root: &Path,
    configs: &BTreeMap<String, GitSource>,
) -> Result<BTreeMap<String, PathBuf>> {
    let path = root.join("profiles/kornik-sources.toml");
    let Some(contents) = read_optional(&path)? else {
        return Ok(BTreeMap::new());
    };
    let local: LocalCheckouts =
        toml::from_str(&contents).with_context(|| format!("parse {}", path.display()))?;
    for name in local.checkouts.keys() {
        ensure!(
            configs.contains_key(name),
            "unknown Git source {name} in {}",
            path.display()
        );
    }
    Ok(local.checkouts)
}
