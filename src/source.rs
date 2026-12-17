use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::config::Component;

#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
pub(crate) enum ComponentSource {
    Local(PathBuf),
    Git { url: String, branch: String },
    Https { url: String, sha256: Option<String> },
}

impl TryFrom<String> for ComponentSource {
    type Error = anyhow::Error;

    fn try_from(uri: String) -> Result<Self> {
        if let Some(path) = uri.strip_prefix("file://") {
            ensure!(!path.is_empty(), "file:// requires a local path");
            return Ok(Self::Local(decode_file_path(path)?));
        }
        if uri.starts_with("git://") || uri.starts_with("git+") {
            let git_uri = uri.strip_prefix("git+").unwrap_or(&uri);
            let (url, branch) = git_uri
                .rsplit_once('#')
                .context("Git source URI requires a #branch fragment")?;
            ensure!(
                ["https://", "ssh://", "git://", "file://"]
                    .iter()
                    .any(|prefix| url
                        .strip_prefix(prefix)
                        .is_some_and(|rest| !rest.is_empty())),
                "Git source requires git+https://, git+ssh://, git+file://, or git://"
            );
            ensure!(!branch.is_empty(), "Git source branch is empty");
            return Ok(Self::Git {
                url: url.to_owned(),
                branch: branch.to_owned(),
            });
        }
        if let Some(remote) = uri.strip_prefix("https://") {
            let (url, sha256) = match remote.split_once('#') {
                Some((url, fragment)) => {
                    let hash = fragment
                        .strip_prefix("sha256=")
                        .context("expected #sha256=<digest>")?;
                    ensure!(
                        hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()),
                        "expected a 64-digit SHA-256 digest"
                    );
                    (url, Some(hash.to_ascii_lowercase()))
                }
                None => (remote, None),
            };
            ensure!(!url.is_empty(), "https:// requires a URL");
            return Ok(Self::Https {
                url: format!("https://{url}"),
                sha256,
            });
        }
        bail!(
            "source must use file://, git+https://, git+ssh://, git+file://, git://, or https://"
        );
    }
}

#[derive(Debug)]
pub(crate) struct FileSources<'config> {
    sources: Vec<(&'config str, &'config ComponentSource, PathBuf)>,
}

impl<'config> FileSources<'config> {
    pub(crate) fn resolve(components: &[&'config Component], root: &Path, home: &Path) -> Self {
        let data_home = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"));
        let mut sources = Vec::new();
        for component in components {
            let Some(source) = component.source.as_ref() else {
                continue;
            };
            let location = match source {
                ComponentSource::Local(path) => root.join(path),
                ComponentSource::Https { url, sha256 } => {
                    let key = format!("{}\0{}", url, sha256.as_deref().unwrap_or(""));
                    let hash = Sha256::digest(key.as_bytes());
                    data_home.join("kornik/downloads").join(format!("{hash:x}"))
                }
                ComponentSource::Git { .. } => continue,
            };
            sources.push((component.name.as_str(), source, location));
        }
        Self { sources }
    }

    pub(crate) fn locations(&self) -> BTreeMap<String, PathBuf> {
        self.sources
            .iter()
            .map(|(name, _, location)| ((*name).to_owned(), location.clone()))
            .collect()
    }

    pub(crate) fn inspect(&self, describe: bool) -> Result<()> {
        for (name, source, location) in &self.sources {
            if describe {
                println!("{name}: source {}", location.display());
            }
            match source {
                ComponentSource::Local(_) => ensure!(
                    location.try_exists()?,
                    "local source is missing: {}",
                    location.display()
                ),
                ComponentSource::Https { sha256, .. } => {
                    cached(location, sha256.as_deref())?;
                }
                ComponentSource::Git { .. } => {
                    bail!("unexpected Git source in file source handler")
                }
            }
        }
        Ok(())
    }

    pub(crate) fn fetch(&self) -> Result<()> {
        for (name, source, location) in &self.sources {
            let ComponentSource::Https { url, sha256 } = source else {
                continue;
            };
            if cached(location, sha256.as_deref())? {
                continue;
            }
            let parent = location
                .parent()
                .context("download needs a cache directory")?;
            fs::create_dir_all(parent)?;
            let temporary = NamedTempFile::new_in(parent)?;
            let status = Command::new("curl")
                .args([
                    "--disable",
                    "--fail",
                    "--silent",
                    "--show-error",
                    "--location",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--output",
                ])
                .arg(temporary.path())
                .args(["--url", url])
                .status()
                .with_context(|| format!("{name}: start curl"))?;
            ensure!(status.success(), "{name}: HTTPS download failed ({status})");
            cached(temporary.path(), sha256.as_deref())?;
            temporary.as_file().sync_all()?;
            match temporary.persist_noclobber(location) {
                Ok(_) => println!("{name}: cached source at {}", location.display()),
                Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
                    ensure!(
                        cached(location, sha256.as_deref())?,
                        "{name}: concurrent download vanished"
                    );
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("cache HTTPS source for {name}"));
                }
            }
        }
        Ok(())
    }
}

fn cached(path: &Path, expected: Option<&str>) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            metadata.is_file(),
            "cached source is not a regular file: {}",
            path.display()
        ),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).with_context(|| format!("inspect {}", path.display())),
    }
    if let Some(expected) = expected {
        let mut digest = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut digest)?;
        ensure!(
            format!("{:x}", digest.finalize()) == expected,
            "SHA-256 mismatch at {}",
            path.display()
        );
    }
    Ok(true)
}

fn decode_file_path(path: &str) -> Result<PathBuf> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut input = path.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = input
                .next()
                .and_then(hex_digit)
                .context("invalid file URI escape")?;
            let low = input
                .next()
                .and_then(hex_digit)
                .context("invalid file URI escape")?;
            bytes.push(high * 16 + low);
        } else {
            bytes.push(byte);
        }
    }
    ensure!(!bytes.contains(&0), "file source contains a null byte");
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

fn hex_digit(byte: u8) -> Option<u8> {
    u8::try_from(char::from(byte).to_digit(16)?).ok()
}
