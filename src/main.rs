mod config;
mod files;
mod git_sources;
mod layers;
mod profile;
mod source;
mod terminal;
mod toolchain;

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::{Path, PathBuf},
    process::{self, Command},
};

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use config::{CommandSpec, Component, Configuration, Profile};
use git_sources::GitSources;
use layers::Layers;
use profile::{DotfilesProfile, valid_name};
use source::FileSources;
use terminal::Terminal;
use toolchain::Asdf;

fn main() {
    let terminal = Terminal::detect();
    if let Err(error) = Options::read().and_then(|options| run(options, terminal)) {
        terminal.error(&error);
        process::exit(1);
    }
}

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Personal dotfiles manager",
    after_help = "Configuration discovery searches the current directory and its parents, then ~/.dotfiles."
)]
struct Options {
    /// Use kornik.toml from this dotfiles checkout
    #[arg(
        long,
        global = true,
        conflicts_with = "config",
        value_name = "DIRECTORY"
    )]
    repo: Option<PathBuf>,
    /// Read this configuration file
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Select a component. Repeat to select more than one
    #[arg(
        long = "component",
        global = true,
        value_name = "NAME",
        conflicts_with = "all"
    )]
    components: Vec<String>,
    /// Select all available components
    #[arg(long, global = true)]
    all: bool,
    #[command(subcommand)]
    action: Action,
}

impl Options {
    fn read() -> Result<Self> {
        let arguments: Vec<_> = env::args_os().collect();
        let options = Self::parse_from(&arguments);
        // Clap resolves global values at the innermost command. Do not silently
        // select one checkout when a locator was supplied on both sides of it.
        let locations = arguments.iter().skip(1).filter(|argument| {
            let argument = argument.as_encoded_bytes();
            argument == b"--repo"
                || argument.starts_with(b"--repo=")
                || argument == b"--config"
                || argument.starts_with(b"--config=")
        });
        ensure!(
            locations.take(2).count() < 2,
            "choose one of --repo or --config, once"
        );
        Ok(options)
    }
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Show the selected profile and last applied Homebrew revision
    Profile,
    #[command(flatten)]
    Manage(Operation),
}

#[derive(Debug, Subcommand)]
enum Operation {
    /// Inspect the selected components without changing destinations
    Plan,
    /// Configure explicitly selected components
    Apply,
    /// Fetch managed candidates and fast-forward legacy Git sources
    Sync,
    /// Refresh dependencies for explicitly selected components
    Upgrade,
    /// Claim existing clean Git checkouts that match the lockfile
    Adopt,
}

fn run(options: Options, terminal: Terminal) -> Result<()> {
    let config_path = match (options.repo, options.config) {
        (Some(repo), None) => repo.join("kornik.toml"),
        (None, Some(path)) => path,
        (None, None) => default_configuration()?,
        (Some(_), Some(_)) => bail!("choose one of --repo or --config"),
    };
    let source_name = config_path
        .file_name()
        .context("configuration must be a file")?;
    let root = config_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .with_context(|| format!("locate configuration root for {}", config_path.display()))?;
    let root = root.as_path();
    let config_file = root.join(source_name);
    let mut config = Configuration::read(&config_file)?;

    let operation = match options.action {
        Action::Profile => {
            ensure!(
                !options.all && options.components.is_empty(),
                "profile does not take component flags"
            );
            return profile_report(root, config.profile.as_ref(), "status");
        }
        Action::Manage(operation) => operation,
    };
    ensure!(
        matches!(operation, Operation::Plan) || options.all || !options.components.is_empty(),
        "choose --all or --component"
    );
    let names = options.components.into_iter().collect();
    let layers = Layers::read(root, std::mem::take(&mut config.profiles))?;
    let mut selected_profile = None;
    if !layers.is_empty() {
        selected_profile = profile_name(root, config.profile.as_ref(), true)?;
        layers.apply(
            selected_profile
                .as_deref()
                .context("resolve profile layers")?,
            &mut config.components,
        )?;
        config.validate()?;
    }

    let components = config.select(&names)?;
    let needs_profile = components
        .iter()
        .any(|component| component.requires_profile);
    if needs_profile
        && matches!(operation, Operation::Apply | Operation::Upgrade)
        && matches!(config.profile, Some(Profile::Dotfiles))
    {
        DotfilesProfile::read(root)?;
    }
    let home = || -> Result<PathBuf> {
        let path = env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME is unset")?;
        let home = path
            .canonicalize()
            .with_context(|| format!("resolve HOME {}", path.display()))?;
        ensure!(home.is_dir(), "HOME must be a directory");
        Ok(home)
    };
    let source_home = components
        .iter()
        .any(|component| component.source.is_some())
        .then(home)
        .transpose()?;
    let file_sources = source_home
        .as_ref()
        .map(|home| FileSources::resolve(&components, root, home));
    let mut locations = file_sources
        .as_ref()
        .map(FileSources::locations)
        .unwrap_or_default();
    let git_configs: BTreeMap<_, _> = config
        .components
        .iter()
        .filter_map(|component| {
            component
                .git_definition()
                .map(|source| (component.name.clone(), source))
        })
        .collect();
    let managed = components
        .iter()
        .any(|component| component.git_source().is_some())
        .then(|| {
            GitSources::resolve(
                &git_configs,
                root,
                source_home.as_deref().context("resolve Git source home")?,
            )
        })
        .transpose()?;
    if let Some(sources) = &managed {
        locations.extend(sources.checkouts.clone());
    }
    let checkouts = &locations;
    let verify = |component: &Component, checkout: &Path| {
        run_commands(
            root,
            component,
            "verify",
            &component.verify,
            None,
            Some(checkout),
        )
    };
    match operation {
        Operation::Plan => {
            if let Some(sources) = &file_sources {
                sources.inspect(true)?;
            }
            if needs_profile || selected_profile.is_some() {
                profile_report(root, config.profile.as_ref(), "plan")?;
            }
            if let Some(sources) = &managed {
                sources.plan(&components)?;
            }
            let plans = files::inspect(&components, root, &home()?, checkouts, true)?;
            for (component, plan) in components.iter().zip(plans) {
                terminal.heading(&component.name);
                describe_commands("prepare", &component.prepare);
                plan.describe();
                for tool in &component.tools {
                    println!("  asdf install {} {}", tool.name, tool.version);
                }
                describe_commands("verify", &component.verify);
                describe_commands("apply", &component.apply);
            }
        }
        Operation::Apply => {
            let home = home()?;
            if let Some(sources) = &file_sources {
                sources.inspect(false)?;
            }
            // Inspect every selected component before running the first mutating command.
            files::inspect(&components, root, &home, checkouts, true)?;
            let mut asdf = Asdf::inspect(root, &components)?;
            let profile = if selected_profile.is_some() {
                selected_profile
            } else {
                profile_name(root, config.profile.as_ref(), needs_profile)?
            };
            let session = managed
                .as_ref()
                .map(|sources| sources.open(&components, false, true))
                .transpose()?
                .flatten();
            let has_source_step = file_sources.is_some() || session.is_some();
            let mut progress =
                terminal.progress("Apply", components.len() + usize::from(has_source_step));
            if has_source_step {
                progress.step("Prepare sources", || {
                    if let Some(sources) = &file_sources {
                        sources.fetch()?;
                    }
                    if let Some(sources) = &session {
                        sources.apply(&components, verify)?;
                    }
                    Ok(())
                })?;
            }
            let mut plans = files::inspect(&components, root, &home, checkouts, false)?;
            for (index, component) in components.iter().enumerate() {
                progress.step(&component.name, || {
                    let checkout = component
                        .git_source()
                        .and_then(|name| checkouts.get(name))
                        .map(PathBuf::as_path);
                    run_commands(
                        root,
                        component,
                        "prepare",
                        &component.prepare,
                        profile.as_deref(),
                        checkout,
                    )?;
                    if !component.prepare.is_empty() {
                        plans = files::inspect(&components, root, &home, checkouts, false)?;
                    }
                    plans
                        .get(index)
                        .context("missing component file plan")?
                        .apply(root, &home)?;
                    if let Some(asdf) = &mut asdf {
                        asdf.install(root, &component.tools)?;
                    }
                    run_commands(
                        root,
                        component,
                        "apply",
                        &component.apply,
                        profile.as_deref(),
                        checkout,
                    )?;
                    Ok(())
                })?;
            }
            progress.finish();
        }
        Operation::Sync => {
            let legacy = components
                .iter()
                .any(|component| !component.sources.is_empty() || component.sync_profile_registry);
            let mut progress =
                terminal.progress("Sync", usize::from(managed.is_some()) + usize::from(legacy));
            if let Some(sources) = &managed {
                progress.step("Fetch managed candidates", || {
                    if let Some(session) = sources.open(&components, false, false)? {
                        session.sync(&components)?;
                    }
                    Ok(())
                })?;
            }
            if legacy {
                progress.step("Fast-forward configured checkouts", || {
                    sync(root, &components, config.profile.as_ref())
                })?;
            }
            progress.finish();
        }
        Operation::Upgrade => {
            let mut asdf = Asdf::inspect(root, &components)?;
            let profile = if selected_profile.is_some() {
                selected_profile
            } else {
                profile_name(root, config.profile.as_ref(), needs_profile)?
            };
            let unmanaged = components
                .iter()
                .filter(|component| component.git_source().is_none());
            let mut progress = terminal.progress(
                "Upgrade",
                unmanaged.clone().count() + usize::from(managed.is_some()),
            );
            if let Some(sources) = &managed {
                files::inspect(&components, root, &home()?, checkouts, true)?;
                progress.step("Verify and activate managed sources", || {
                    if let Some(mut session) = sources.open(&components, false, true)? {
                        session.upgrade(&components, verify, |component| {
                            if let Some(asdf) = &mut asdf {
                                asdf.install(root, &component.tools)?;
                            }
                            let checkout = checkouts.get(&component.name).map(PathBuf::as_path);
                            run_commands(
                                root,
                                component,
                                "upgrade",
                                &component.upgrade,
                                profile.as_deref(),
                                checkout,
                            )
                        })?;
                    }
                    Ok(())
                })?;
            }
            for component in unmanaged {
                progress.step(&component.name, || {
                    if let Some(asdf) = &mut asdf {
                        asdf.install(root, &component.tools)?;
                    }
                    run_commands(
                        root,
                        component,
                        "upgrade",
                        &component.upgrade,
                        profile.as_deref(),
                        None,
                    )?;
                    Ok(())
                })?;
            }
            progress.finish();
        }
        Operation::Adopt => {
            let sources = managed
                .as_ref()
                .context("select a component with a managed Git source")?;
            files::inspect(&components, root, &home()?, checkouts, true)?;
            let mut progress = terminal.progress("Adopt", 1);
            progress.step("Check and adopt existing checkouts", || {
                if let Some(session) = sources.open(&components, true, false)? {
                    session.adopt(&components)?;
                }
                Ok(())
            })?;
            progress.finish();
        }
    }
    Ok(())
}

fn default_configuration() -> Result<PathBuf> {
    let current = env::current_dir().context("resolve working directory")?;
    for directory in current.ancestors() {
        let candidate = directory.join("kornik.toml");
        match candidate.symlink_metadata() {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("inspect {}", candidate.display()));
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let candidate = PathBuf::from(home).join(".dotfiles/kornik.toml");
        match candidate.symlink_metadata() {
            Ok(_) => return Ok(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("inspect {}", candidate.display()));
            }
        }
    }
    bail!("no kornik.toml found; use --repo DIRECTORY or --config FILE");
}

fn configured_command(root: &Path, command: &CommandSpec) -> Command {
    let program = Path::new(&command.program);
    let executable = if program.components().count() > 1 {
        root.join(program)
    } else {
        program.to_owned()
    };
    let mut child = Command::new(executable);
    child.current_dir(root).args(&command.arguments);
    child
}

fn profile_report(root: &Path, profile: Option<&Profile>, action: &str) -> Result<()> {
    let profile = profile.context("no profile command is configured")?;
    let command = match profile {
        Profile::Dotfiles => return DotfilesProfile::read(root)?.describe(action == "status"),
        Profile::Command(command) => command,
    };
    let status = configured_command(root, command)
        .arg(action)
        .status()
        .with_context(|| format!("run profile {action}"))?;
    ensure!(status.success(), "profile {action} exited with {status}");
    Ok(())
}

fn profile_name(root: &Path, profile: Option<&Profile>, required: bool) -> Result<Option<String>> {
    if !required {
        return Ok(None);
    }
    let profile = profile.context("a selected component requires a profile command")?;
    let command = match profile {
        Profile::Dotfiles => return DotfilesProfile::registered_name(root).map(Some),
        Profile::Command(command) => command,
    };
    let output = configured_command(root, command)
        .output()
        .context("resolve workstation profile")?;
    ensure!(
        output.status.success(),
        "resolve workstation profile: {}",
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    let name = String::from_utf8(output.stdout).context("decode profile name")?;
    let name = name.trim_end_matches(['\n', '\r']);
    ensure!(valid_name(name), "profile command returned an invalid name");
    Ok(Some(name.to_owned()))
}

fn describe_commands(label: &str, commands: &[CommandSpec]) {
    for command in commands {
        println!("  {label} {} {:?}", command.program, command.arguments);
    }
}

fn run_commands(
    root: &Path,
    component: &Component,
    label: &str,
    commands: &[CommandSpec],
    profile: Option<&str>,
    checkout: Option<&Path>,
) -> Result<()> {
    for command in commands {
        let mut child = configured_command(root, command);
        if let Some(profile) = profile {
            child.env("DOTFILES_PROFILE", profile);
        }
        if let Some(checkout) = checkout {
            child.env("KORNIK_SOURCE_CHECKOUT", checkout);
        }
        println!("{}: {label} {}", component.name, command.program);
        let status = child
            .status()
            .with_context(|| format!("{}: {label} {}", component.name, command.program))?;
        ensure!(
            status.success(),
            "{}: {label} {} exited with {status}",
            component.name,
            command.program
        );
    }
    Ok(())
}

fn sync(root: &Path, components: &[&Component], profile: Option<&Profile>) -> Result<()> {
    let mut paths: Vec<_> = components
        .iter()
        .flat_map(|component| component.sources.iter().map(|path| root.join(path)))
        .collect();
    if components
        .iter()
        .any(|component| component.sync_profile_registry)
    {
        ensure!(
            matches!(profile, Some(Profile::Dotfiles)),
            "sync_profile_registry requires profile.kind = \"dotfiles\""
        );
        paths.push(DotfilesProfile::registry(root)?);
    }

    let mut sources = BTreeSet::new();
    for path in paths {
        let source = path
            .canonicalize()
            .with_context(|| format!("locate Git source {}", path.display()))?;
        let worktree = git_output(&source, &["rev-parse", "--show-toplevel"])?;
        let worktree = String::from_utf8(worktree).context("decode worktree root")?;
        ensure!(
            Path::new(worktree.trim_end_matches('\n')).canonicalize()? == source,
            "source points inside another Git worktree: {}",
            source.display()
        );
        git_output(&source, &["rev-parse", "--verify", "@{upstream}"])?;
        sources.insert(source);
    }
    for source in &sources {
        ensure_clean(source)?;
    }
    for source in sources {
        ensure_clean(&source)?;
        let status = git(&source)
            .args([
                "pull",
                "--ff-only",
                "--no-rebase",
                "--no-autostash",
                "--no-recurse-submodules",
            ])
            .status()
            .with_context(|| format!("fast-forward {}", source.display()))?;
        ensure!(
            status.success(),
            "could not fast-forward {} ({status})",
            source.display()
        );
    }
    Ok(())
}

fn ensure_clean(source: &Path) -> Result<()> {
    let git_status = git_output(
        source,
        &[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ],
    )?;
    ensure!(
        git_status.is_empty(),
        "Git source has local changes: {}",
        source.display()
    );
    Ok(())
}

fn git(source: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(source).env("GIT_OPTIONAL_LOCKS", "0");
    git
}

fn git_output(source: &Path, arguments: &[&str]) -> Result<Vec<u8>> {
    let output = git(source)
        .args(arguments)
        .output()
        .with_context(|| format!("run Git in {}", source.display()))?;
    ensure!(
        output.status.success(),
        "Git in {}: {}",
        source.display(),
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    Ok(output.stdout)
}
