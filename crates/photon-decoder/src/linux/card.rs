//! Opening the graphics card's video decoder, before the child gives everything up.
//!
//! A driver opens some 800 files and starts threads while it loads, and none of either
//! afterwards. So it is loaded first, before a single packet is read, behind a Landlock
//! domain of its own: it can read the system's files and use the one card. The final
//! confinement then binds its threads too.

use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use landlock::{
    ABI, Access as _, AccessFs, AccessNet, CompatLevel, Compatible as _, Ruleset, RulesetAttr as _,
    RulesetCreatedAttr as _, path_beneath_rules,
};
use photon_codec::vaapi::Display;
use photon_codec::vaapi::display::RENDER_NODES;
use photon_codec::vaapi::h264_decode::H264Decoder;

use super::confine::ConfineError;
use crate::wire::SetupStep;

/// Drivers whose needs are known, by their kernel module: `just vaapi-syscall-trace` lists
/// them, and [`super::confine`] allows them. On any other card H.264 is decoded in software.
const TRACED: [&str; 1] = ["amdgpu"];

/// Where a driver, its libraries and its settings are installed, and where it reads about
/// the cards in the machine. Nobody's own files.
const SYSTEM: [&str; 12] = [
    "/dev/dri",
    "/etc",
    "/lib",
    "/lib64",
    "/nix/store",
    "/proc/cpuinfo",
    "/proc/meminfo",
    "/proc/self",
    "/run/opengl-driver",
    "/sys",
    "/usr/lib",
    "/usr/share",
];

/// The card's decoder, ready for any number of tracks.
///
/// # Errors
///
/// [`ConfineError`] when there is no card this knows, or it does not decode H.264.
pub(super) fn open() -> Result<Arc<Display>, ConfineError> {
    let driver = ConfineError::library(SetupStep::Driver);
    let node = RENDER_NODES
        .into_iter()
        .map(Path::new)
        .find(|node| kernel_driver(node).is_some_and(|name| TRACED.contains(&name.as_str())))
        .ok_or_else(|| ConfineError {
            step: SetupStep::Driver,
            source: io::ErrorKind::NotFound.into(),
        })?;
    allow_only(node)?;
    let node = node.to_str().unwrap_or_default();
    let display = Arc::new(Display::open(node).map_err(&driver)?);
    // The driver may be there and the codec not: some distributions build it without.
    H264Decoder::on(Arc::clone(&display)).map_err(driver)?;
    Ok(display)
}

/// The kernel module behind a render node.
fn kernel_driver(node: &Path) -> Option<String> {
    let link = Path::new("/sys/class/drm")
        .join(node.file_name()?)
        .join("device/driver");
    let module = std::fs::read_link(link).ok()?;
    Some(module.file_name()?.to_str()?.to_owned())
}

/// Read the system's files, use `node`, and nothing else. Threads started later inherit it.
fn allow_only(node: &Path) -> Result<(), ConfineError> {
    const NEWEST: ABI = ABI::V6;
    let libraries = std::env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
    let read = SYSTEM
        .into_iter()
        .map(PathBuf::from)
        .chain(std::env::split_paths(&libraries).filter(|path| path.is_absolute()));
    let all = AccessFs::from_all(NEWEST);
    let look = AccessFs::from_read(NEWEST) & !AccessFs::Execute;
    let card = AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::IoctlDev;
    Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(all)
        .and_then(|rules| rules.handle_access(AccessNet::from_all(NEWEST)))
        .and_then(Ruleset::create)
        .and_then(|rules| rules.add_rules(path_beneath_rules(read, look)))
        .and_then(|rules| rules.add_rules(path_beneath_rules([node], card)))
        .and_then(landlock::RulesetCreated::restrict_self)
        .map_err(ConfineError::library(SetupStep::Landlock))?;
    Ok(())
}
