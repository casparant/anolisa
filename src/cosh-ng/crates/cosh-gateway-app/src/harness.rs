//! User-owned executable discovery for terminal and desktop clients.
//! The registry contains no launch arguments, credentials or conversation state.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{CliError, Reporter};

const VERSION: u32 = 1;
const KNOWN: &[&str] = &[
    "cosh-core",
    "agy",
    "codex",
    "grok",
    "claude-code-acp",
    "opencode",
    "gemini",
    "goose",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    version: u32,
    default: Option<String>,
    programs: BTreeMap<String, PathBuf>,
}

fn registry_path() -> Result<PathBuf, CliError> {
    let root = env::var_os("COSH_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".copilot-shell")))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| CliError::Registry("set an absolute COSH_HOME or HOME".into()))?;
    Ok(root.join("cosh/harnesses.toml"))
}

fn io_error(error: io::Error) -> CliError {
    CliError::Registry(error.to_string())
}

fn read(path: &Path) -> Result<Registry, CliError> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Ok(Registry {
                version: VERSION,
                default: None,
                programs: BTreeMap::new(),
            });
        }
        Err(err) => return Err(io_error(err)),
    };
    if !metadata.is_file() || metadata.len() > 65536 || !private(&metadata) {
        return Err(CliError::Registry(
            "expected a user-owned registry without shared write access".into(),
        ));
    }
    let text = fs::read_to_string(path).map_err(io_error)?;
    let registry: Registry =
        toml::from_str(&text).map_err(|_| CliError::Registry("invalid harnesses.toml".into()))?;
    if registry.version != VERSION {
        return Err(CliError::Registry(
            "unsupported harnesses.toml version".into(),
        ));
    }
    Ok(registry)
}

fn private(metadata: &fs::Metadata) -> bool {
    metadata.uid() == nix::unistd::Uid::effective().as_raw() && metadata.mode() & 0o022 == 0
}

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
}

impl Registry {
    fn prefer(&mut self, id: String) -> Result<(), CliError> {
        if id == "auto" {
            self.default = None;
        } else if KNOWN.contains(&id.as_str())
            && self
                .programs
                .get(&id)
                .is_some_and(|path| path.file_name() == Some(id.as_ref()) && executable(path))
        {
            self.default = Some(id);
        } else {
            return Err(CliError::InvalidInput(
                "unavailable harness; run cosh agent discover and select a listed ID".into(),
            ));
        }
        Ok(())
    }

    fn save(&self, path: &Path) -> Result<(), CliError> {
        let dir = path
            .parent()
            .ok_or_else(|| CliError::Registry("missing directory".into()))?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io_error)?;
        let metadata = dir.symlink_metadata().map_err(io_error)?;
        if !metadata.is_dir() || !private(&metadata) {
            return Err(CliError::Registry(
                "expected a private cosh state directory".into(),
            ));
        }
        let contents =
            toml::to_string_pretty(self).map_err(|err| CliError::Registry(err.to_string()))?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(io_error)?;
        temp.write_all(contents.as_bytes()).map_err(io_error)?;
        temp.persist(path).map_err(|err| io_error(err.error))?;
        Ok(())
    }

    fn report(&self, path: &Path, reporter: &Reporter) -> Result<u8, CliError> {
        reporter.event("harnesses", json!({"path":path, "registry": self}))?;
        Ok(0)
    }
}

pub(super) fn discover(default: Option<String>, reporter: &Reporter) -> Result<u8, CliError> {
    let path = registry_path()?;
    let mut registry = read(&path)?;
    let search = env::var_os("PATH").unwrap_or_default();
    // Do not persist relative PATH entries from an arbitrary working tree.
    let dirs: Vec<_> = env::split_paths(&search)
        .filter(|dir| dir.is_absolute())
        .collect();
    registry.programs.clear();
    for &id in KNOWN {
        if let Some(program) = dirs.iter().map(|dir| dir.join(id)).find(|p| executable(p)) {
            registry.programs.insert(id.into(), program);
        }
    }
    if let Some(id) = default {
        registry.prefer(id)?;
    } else if registry
        .default
        .as_ref()
        .is_some_and(|id| !registry.programs.contains_key(id))
    {
        registry.default = None;
    }
    registry.save(&path)?;
    registry.report(&path, reporter)
}

pub(super) fn select(id: String, reporter: &Reporter) -> Result<u8, CliError> {
    let path = registry_path()?;
    let mut registry = read(&path)?;
    registry.prefer(id)?;
    registry.save(&path)?;
    registry.report(&path, reporter)
}

pub(super) fn list(reporter: &Reporter) -> Result<u8, CliError> {
    let path = registry_path()?;
    read(&path)?.report(&path, reporter)
}

pub(super) fn print_registry(fields: &Value) {
    let registry = &fields["registry"];
    println!("Registry: {}", fields["path"]);
    println!(
        "Default: {}",
        registry["default"]
            .as_str()
            .unwrap_or("auto")
            .escape_default()
    );
    if let Some(programs) = registry["programs"].as_object() {
        for (id, program) in programs {
            println!("  {:<18} {program}", id.escape_default());
        }
    }
}
