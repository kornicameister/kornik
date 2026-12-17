use std::{collections::BTreeSet, path::Path, process::Command};

use anyhow::{Context, Result, ensure};

use crate::config::{Component, Toolchain};

#[derive(Debug)]
pub(crate) struct Asdf {
    plugins: BTreeSet<String>,
}

impl Asdf {
    pub(crate) fn inspect(root: &Path, components: &[&Component]) -> Result<Option<Self>> {
        let tools: Vec<_> = components
            .iter()
            .flat_map(|component| &component.tools)
            .collect();
        if tools.is_empty() {
            return Ok(None);
        }
        let output = Command::new("asdf")
            .current_dir(root)
            .args(["plugin", "list"])
            .output()
            .context("selected tools require an existing asdf installation on PATH")?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        ensure!(
            output.status.success() || stderr.trim_end() == "No plugins installed",
            "list asdf plugins: {}",
            stderr.trim_end()
        );
        let installed = String::from_utf8(output.stdout).context("decode asdf plugin list")?;
        let plugins: BTreeSet<_> = installed.lines().map(str::to_owned).collect();
        for tool in tools {
            ensure!(
                plugins.contains(&tool.name) || tool.plugin.is_some(),
                "asdf plugin {} is missing; configure its plugin URL",
                tool.name
            );
        }
        Ok(Some(Self { plugins }))
    }

    pub(crate) fn install(&mut self, root: &Path, tools: &[Toolchain]) -> Result<()> {
        for tool in tools {
            if !self.plugins.contains(&tool.name) {
                let url = tool.plugin.as_deref().context("missing plugin URL")?;
                run(root, &["plugin", "add", &tool.name, url])?;
                self.plugins.insert(tool.name.clone());
            }
            println!("  asdf install {} {}", tool.name, tool.version);
            run(root, &["install", &tool.name, &tool.version])?;
        }
        Ok(())
    }
}

fn run(root: &Path, arguments: &[&str]) -> Result<()> {
    let action = arguments.first().context("missing asdf command")?;
    let status = Command::new("asdf")
        .current_dir(root)
        .args(arguments)
        .status()
        .with_context(|| format!("run asdf {}", action))?;
    ensure!(status.success(), "asdf {} exited with {status}", action);
    Ok(())
}
