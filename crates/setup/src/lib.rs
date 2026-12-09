//! Downloading the official Typst and TinyTeX releases into per-user folders when a machine lacks
//! them (`docs/TOOLCHAIN-SETUP.vi.md`).
//!
//! Nothing here runs without an explicit request: [`plan`] only describes what an install would
//! do, for the caller to show and confirm; [`install`] then downloads with `curl`, checks the
//! pinned SHA-256 before anything is unpacked, unpacks into a staging folder beside the target and
//! renames it into place. The tools stay separate programs; TypesetCraft only runs them.

#![forbid(unsafe_code)]

mod manifest;
mod unpack;

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::json;
use sha2::{Digest, Sha256};
use typesetcraft_build::Toolchain;

pub use manifest::{Release, TINYTEX_VERSION, TYPST_VERSION};

/// The file written beside an installed component, so TypesetCraft knows it put it there.
pub const MARKER: &str = "typesetcraft-install.json";
const POLL: Duration = Duration::from_millis(100);
/// TeX Live's package repository: CTAN's redirector to a nearby mirror, over HTTPS.
pub const CTAN: &str = "https://mirror.ctan.org/systems/texlive/tlnet";
/// Packages `tlmgr` installs for [`Component::Biber`].
pub const BIBER_PACKAGES: [&str; 2] = ["biber", "biblatex"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Component {
    Typst,
    TinyTex,
    Biber,
}

impl Component {
    pub const ALL: [Component; 3] = [Component::Typst, Component::TinyTex, Component::Biber];

    pub fn id(self) -> &'static str {
        match self {
            Component::Typst => "typst",
            Component::TinyTex => "tinytex",
            Component::Biber => "biber",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Component::Typst => "Typst",
            Component::TinyTex => "TinyTeX",
            Component::Biber => "biber + biblatex",
        }
    }

    /// What the component provides, for a status row: present or not, a TeX may be another
    /// distribution than TinyTeX.
    pub fn role(self) -> &'static str {
        match self {
            Component::Typst => "Typst",
            Component::TinyTex => "TeX",
            Component::Biber => "biber",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|component| component.id() == id)
    }

    /// The licence of what is downloaded, for the confirmation.
    pub fn licence(self) -> &'static str {
        match self {
            Component::Typst => "Apache-2.0",
            Component::TinyTex => "GPL-2.0 (TinyTeX) and the free licences of the TeX Live packages it contains",
            Component::Biber => "Artistic-2.0 (biber) and LPPL-1.3c (biblatex)",
        }
    }
}

/// How the component is fetched.
#[derive(Clone, Debug)]
pub enum Source {
    /// One archive, checked against its pinned SHA-256.
    Archive(Release),
    /// TeX Live's package manager, run with mandatory download verification (fails without a verifier).
    Tlmgr { program: PathBuf, packages: Vec<String> },
}

/// What an install would do; shown to the user before anything is downloaded.
#[derive(Clone, Debug)]
pub struct Plan {
    pub component: Component,
    pub version: String,
    pub source: Source,
    /// The folder the component is installed into (for tlmgr: the TeX root it adds to).
    pub destination: PathBuf,
    /// Run after installing to prove it works: a program inside `destination`, its arguments and
    /// the text its output must contain.
    pub check: Check,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub expect: String,
}

impl Plan {
    /// Where the files come from, for the confirmation.
    pub fn origin(&self) -> String {
        match &self.source {
            Source::Archive(release) => release.url.to_string(),
            Source::Tlmgr { program, packages } => {
                format!(
                    "{0} --verify-downloads --require-verification --repository {CTAN} update --self, {0} --verify-downloads --require-verification --repository {CTAN} install {1}",
                    program.display(),
                    packages.join(" ")
                )
            }
        }
    }

    /// Bytes to download, when known exactly.
    pub fn download_size(&self) -> Option<u64> {
        match &self.source {
            Source::Archive(release) => Some(release.size),
            Source::Tlmgr { .. } => None,
        }
    }

    /// Roughly what the component takes once installed.
    pub fn installed_estimate(&self) -> u64 {
        match &self.source {
            Source::Archive(release) => release.unpacked_estimate,
            Source::Tlmgr { .. } => manifest::BIBER_ESTIMATE,
        }
    }

    pub fn sha256(&self) -> Option<&str> {
        match &self.source {
            Source::Archive(release) => Some(release.sha256),
            Source::Tlmgr { .. } => None,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "component": self.component.id(),
            "name": self.component.label(),
            "version": self.version,
            "from": self.origin(),
            "downloadBytes": self.download_size(),
            "installedBytesEstimate": self.installed_estimate(),
            "sha256": self.sha256(),
            "destination": self.destination.display().to_string(),
            "licence": self.component.licence(),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("{0} is already installed: {1}")]
    AlreadyInstalled(&'static str, String),
    #[error("{0}")]
    Unavailable(String),
    #[error("{} already exists and was not installed by TypesetCraft; remove or rename it first", .0.display())]
    DestinationExists(PathBuf),
    #[error("installing needs the `curl` command on PATH")]
    NoCurl,
    #[error("could not connect to {0}; check the network connection and try again")]
    Offline(String),
    #[error("download failed: {0}")]
    Download(String),
    #[error("the download is {actual} bytes, but {expected} were expected; nothing was installed")]
    SizeMismatch { expected: u64, actual: u64 },
    #[error("the download's SHA-256 is {actual}, but {expected} was expected; the file was deleted and nothing was installed")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("the archive could not be unpacked: {0}")]
    Unpack(String),
    #[error("the archive was refused: {0}")]
    Unsafe(String),
    #[error("the installed program did not work: {0}")]
    Check(String),
    #[error("{0}")]
    Tlmgr(String),
    #[error("cancelled; nothing was installed")]
    Cancelled,
    #[error("{0}")]
    Io(String),
}

impl From<io::Error> for SetupError {
    fn from(error: io::Error) -> Self {
        SetupError::Io(error.to_string())
    }
}

/// What [`plan`] needs to know about the machine; [`Machine::detect`] reads the real one.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub toolchain: Toolchain,
    pub typst_dir: Option<PathBuf>,
    pub tinytex_dir: Option<PathBuf>,
}

impl Machine {
    pub fn detect() -> Self {
        Self { toolchain: Toolchain::detect(), typst_dir: typesetcraft_build::managed_typst_dir(), tinytex_dir: typesetcraft_build::tinytex_dir() }
    }

    /// Whether `component` is present, and where.
    pub fn installed(&self, component: Component) -> Option<&Path> {
        let tool = match component {
            Component::Typst => self.toolchain.typst.as_ref(),
            Component::TinyTex => {
                [&self.toolchain.latexmk, &self.toolchain.pdflatex, &self.toolchain.xelatex, &self.toolchain.lualatex].into_iter().flatten().next()
            }
            Component::Biber => self.toolchain.biber.as_ref(),
        };
        tool.map(|tool| tool.path.as_path())
    }
}

/// One row of [`status`]: where a component is, or what installing it would do.
#[derive(Debug)]
pub struct Status {
    pub component: Component,
    pub installed: Option<PathBuf>,
    /// The install on offer, or why there is none (`AlreadyInstalled` when `installed` is set).
    pub plan: Result<Plan, SetupError>,
}

impl Status {
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "component": self.component.id(),
            "name": self.component.label(),
            "role": self.component.role(),
            "installed": self.installed.as_ref().map(|path| path.display().to_string()),
            "plan": self.plan.as_ref().ok().map(Plan::to_json),
            "unavailable": self.plan.as_ref().err().filter(|_| self.installed.is_none()).map(ToString::to_string),
        })
    }
}

/// Every component, present or not.
pub fn status(machine: &Machine) -> Vec<Status> {
    Component::ALL
        .into_iter()
        .map(|component| Status { component, installed: machine.installed(component).map(Path::to_path_buf), plan: plan(component, machine) })
        .collect()
}

/// Describes installing `component` on `machine`, or says why it is not offered.
pub fn plan(component: Component, machine: &Machine) -> Result<Plan, SetupError> {
    if let Some(path) = machine.installed(component) {
        return Err(SetupError::AlreadyInstalled(component.label(), path.display().to_string()));
    }
    let unsupported = || SetupError::Unavailable(format!("there is no {} download for this platform yet", component.label()));
    match component {
        Component::Typst => {
            let release = manifest::typst().ok_or_else(unsupported)?;
            let destination = machine.typst_dir.clone().ok_or_else(|| SetupError::Unavailable("no per-user data folder (HOME is not set)".into()))?;
            refuse_foreign(&destination)?;
            let program = if cfg!(windows) { "typst.exe" } else { "typst" };
            Ok(Plan {
                component,
                version: release.version.into(),
                source: Source::Archive(release),
                check: Check { program: destination.join(program), args: vec!["--version".into()], expect: release.version.into() },
                destination,
            })
        }
        Component::TinyTex => {
            let release = manifest::tinytex().ok_or_else(unsupported)?;
            let destination = machine.tinytex_dir.clone().ok_or_else(|| SetupError::Unavailable("no home folder (HOME is not set)".into()))?;
            refuse_foreign(&destination)?;
            let bin = typesetcraft_build::tinytex_bin_dir(&destination).ok_or_else(unsupported)?;
            Ok(Plan {
                component,
                version: release.version.into(),
                source: Source::Archive(release),
                check: Check { program: bin.join("pdflatex"), args: vec!["--version".into()], expect: "pdfTeX".into() },
                destination,
            })
        }
        Component::Biber => {
            // Only into a TinyTeX that is the TeX in use: mixing it into another distribution would
            // give that distribution a biber built for a different biblatex.
            let root = machine.tinytex_dir.clone().filter(|root| root.is_dir());
            let bin = root.as_deref().and_then(typesetcraft_build::tinytex_bin_dir);
            let tex = machine.installed(Component::TinyTex);
            let (Some(root), Some(bin)) = (root, bin) else {
                return Err(SetupError::Unavailable(match tex {
                    Some(_) => "biber is offered only for TinyTeX; install it with your TeX distribution's package manager (for example `tlmgr install biber biblatex` or `apt install biber`)".into(),
                    None => "install TinyTeX first; biber is added to it with tlmgr".into(),
                }));
            };
            if !tex.is_some_and(|path| path.starts_with(&bin)) {
                return Err(SetupError::Unavailable(format!(
                    "the TeX in use is not the TinyTeX in {}; install biber with your TeX distribution's package manager",
                    root.display()
                )));
            }
            let program = bin.join(if cfg!(windows) { "tlmgr.bat" } else { "tlmgr" });
            Ok(Plan {
                component,
                version: "latest from CTAN".into(),
                source: Source::Tlmgr { program, packages: BIBER_PACKAGES.iter().map(|package| package.to_string()).collect() },
                check: Check { program: bin.join("biber"), args: vec!["--version".into()], expect: "biber".into() },
                destination: root,
            })
        }
    }
}

/// A folder already at `destination` is replaced only when TypesetCraft installed it.
fn refuse_foreign(destination: &Path) -> Result<(), SetupError> {
    if fs::symlink_metadata(destination).is_ok() && !destination.join(MARKER).is_file() {
        return Err(SetupError::DestinationExists(destination.to_path_buf()));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Downloading,
    Verifying,
    Unpacking,
    /// `tlmgr` is running; it reports no byte counts.
    Installing,
    Checking,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Downloading => "Downloading",
            Stage::Verifying => "Verifying",
            Stage::Unpacking => "Unpacking",
            Stage::Installing => "Installing",
            Stage::Checking => "Checking",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    /// Zero when unknown.
    pub total: u64,
}

/// What a finished install left on disk.
#[derive(Clone, Debug)]
pub struct Installed {
    pub component: Component,
    pub destination: PathBuf,
    /// The first line the check program printed, such as `typst 0.15.1 (…)`.
    pub version_line: String,
}

/// Runs `plan`. Stops at the next step boundary (within a fraction of a second) once `cancel` is
/// set; a cancelled or failed install leaves the destination as it was.
pub fn install(plan: &Plan, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<Installed, SetupError> {
    match &plan.source {
        Source::Archive(release) => install_archive(plan, release, cancel, progress),
        Source::Tlmgr { program, packages } => {
            progress(Progress { stage: Stage::Installing, done: 0, total: 0 });
            // Require verification for both the self-update and packages, even without GPG.
            // A missing verifier must fail closed, never silently fall back to checksums alone.
            run_tool(program, &tlmgr_args(&["update".into(), "--self".into()]), cancel, SetupError::Tlmgr)?;
            let mut args = vec!["install".to_string()];
            args.extend(packages.iter().cloned());
            run_tool(program, &tlmgr_args(&args), cancel, SetupError::Tlmgr)?;
            check(plan, &plan.destination, cancel, progress)
        }
    }
}

fn tlmgr_args(action: &[String]) -> Vec<String> {
    let mut args = vec!["--verify-downloads".into(), "--require-verification".into(), "--repository".into(), CTAN.into()];
    args.extend_from_slice(action);
    args
}

fn install_archive(plan: &Plan, release: &Release, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<Installed, SetupError> {
    refuse_foreign(&plan.destination)?;
    let parent = plan.destination.parent().ok_or_else(|| SetupError::Io("the install folder has no parent".into()))?;
    fs::create_dir_all(parent)?;
    // Beside the destination, so the final step is a rename on one file system. Dropped (and so
    // deleted) on every early return.
    let work = tempfile::Builder::new().prefix(".typesetcraft-setup-").tempdir_in(parent)?;
    let archive = work.path().join("download.tar.xz");
    download(release.url, release.size, &archive, cancel, progress)?;

    progress(Progress { stage: Stage::Verifying, done: 0, total: release.size });
    let actual = sha256_file(&archive, cancel)?;
    if actual != release.sha256 {
        let _ = fs::remove_file(&archive);
        return Err(SetupError::ChecksumMismatch { expected: release.sha256.into(), actual });
    }

    let root = work.path().join("root");
    let limit = release.unpacked_estimate.saturating_mul(4);
    let estimate = release.unpacked_estimate;
    unpack::unpack_tar_xz(&archive, &root, limit, cancel, &mut |done| progress(Progress { stage: Stage::Unpacking, done, total: estimate }))?;
    fs::remove_file(&archive)?;
    let marker = json!({
        "component": plan.component.id(),
        "version": plan.version,
        "url": release.url,
        "sha256": release.sha256,
        "installedAt": SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs()),
    });
    fs::write(root.join(MARKER), format!("{marker:#}\n"))?;
    if cancel.load(Ordering::Relaxed) {
        return Err(SetupError::Cancelled);
    }

    // An earlier TypesetCraft install moves aside first and comes back if this one fails.
    let previous = work.path().join("previous");
    let replaced = fs::symlink_metadata(&plan.destination).is_ok();
    if replaced {
        fs::rename(&plan.destination, &previous)?;
    }
    let restore = |error: SetupError| {
        let _ = fs::remove_dir_all(&plan.destination);
        if replaced {
            let _ = fs::rename(&previous, &plan.destination);
        }
        error
    };
    fs::rename(&root, &plan.destination).map_err(|error| restore(error.into()))?;
    check(plan, &plan.destination, cancel, progress).map_err(restore)
}

fn check(plan: &Plan, destination: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<Installed, SetupError> {
    progress(Progress { stage: Stage::Checking, done: 0, total: 0 });
    let output = run_tool(&plan.check.program, &plan.check.args, cancel, SetupError::Check)?;
    if !output.contains(&plan.check.expect) {
        return Err(SetupError::Check(format!(
            "{} printed {:?}, expected {:?}",
            plan.check.program.display(),
            first_line(&output),
            plan.check.expect
        )));
    }
    Ok(Installed { component: plan.component, destination: destination.to_path_buf(), version_line: first_line(&output).to_string() })
}

fn first_line(text: &str) -> &str {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("")
}

/// Runs `program` in its own process group, returning stdout and stderr together; `failure` wraps
/// the message when it exits unsuccessfully.
fn run_tool(program: &Path, args: &[String], cancel: &AtomicBool, failure: fn(String) -> SetupError) -> Result<String, SetupError> {
    let output = tempfile::tempfile()?;
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| failure(format!("could not run {}: {error}", program.display())))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            typesetcraft_build::stop_child(&mut child);
            return Err(SetupError::Cancelled);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(POLL);
    };
    let text = read_all(output)?;
    if !status.success() {
        let tail: Vec<&str> = text.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(failure(format!("{} exited with {status}: {}", program.display(), tail.join("\n"))));
    }
    Ok(text)
}

fn read_all(mut file: File) -> Result<String, SetupError> {
    use io::Seek;
    file.seek(io::SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take(1 << 20).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The `--proto` value for `url`: HTTPS only, except plain HTTP to this machine (the tests' local
/// server).
fn protocols(url: &str) -> Result<&'static str, SetupError> {
    if url.starts_with("https://") {
        Ok("=https")
    } else if url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:") {
        Ok("=http")
    } else {
        Err(SetupError::Download(format!("refusing a download that is not HTTPS: {url}")))
    }
}

fn host(url: &str) -> String {
    url.split_once("://").map_or(url, |(_, rest)| rest).split(['/', ':']).next().unwrap_or(url).to_string()
}

/// Downloads `url` to `path` with curl, which must deliver exactly `size` bytes.
fn download(url: &str, size: u64, path: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<(), SetupError> {
    let proto = protocols(url)?;
    let errors = tempfile::tempfile()?;
    let mut command = Command::new("curl");
    // `-q` first: ignore ~/.curlrc, which could add options such as a proxy or `--insecure`.
    command
        .args(["-q", "--fail", "--silent", "--show-error", "--location", "--proto", proto, "--proto-redir", proto])
        .args(["--connect-timeout", "20", "--speed-limit", "1024", "--speed-time", "60", "--user-agent", "TypesetCraft/0.1"])
        .arg("--max-filesize")
        .arg(size.to_string())
        .arg("--output")
        .arg(path)
        .arg("--url")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors.try_clone()?);
    if proto == "=https" {
        command.arg("--tlsv1.2");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => SetupError::NoCurl,
        _ => SetupError::Download(format!("could not run curl: {error}")),
    })?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            typesetcraft_build::stop_child(&mut child);
            return Err(SetupError::Cancelled);
        }
        let done = fs::metadata(path).map_or(0, |meta| meta.len());
        progress(Progress { stage: Stage::Downloading, done, total: size });
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(POLL);
    };
    if !status.success() {
        let message = read_all(errors)?.trim().to_string();
        return Err(match status.code() {
            // Could not resolve, connect, finish in time, or complete the TLS handshake.
            Some(6 | 7 | 28 | 35 | 56) => SetupError::Offline(host(url)),
            Some(63) => SetupError::SizeMismatch { expected: size, actual: size.saturating_add(1) },
            _ => SetupError::Download(if message.is_empty() { format!("curl exited with {status}") } else { message }),
        });
    }
    let actual = fs::metadata(path).map_or(0, |meta| meta.len());
    progress(Progress { stage: Stage::Downloading, done: actual, total: size });
    if actual != size {
        return Err(SetupError::SizeMismatch { expected: size, actual });
    }
    Ok(())
}

/// The lowercase hex SHA-256 of the file at `path`.
pub fn sha256_file(path: &Path, cancel: &AtomicBool) -> Result<String, SetupError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(SetupError::Cancelled);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests;
