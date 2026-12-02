//! Updates of installed NeoDesk Companions, from the server they are paired
//! with (never GitHub: customer networks often reach only that server, and
//! the admin decides what goes out).
//!
//! The Companion names its kind, version and, embedded, its profile in its
//! sealed heartbeat. The server's sealed answer says where the newest
//! version's files are (`companion_update: {kind, version, base}`). The
//! Companion then downloads `manifest.json` and `manifest.sig` from there
//! and checks them with a key compiled into it, so the server can't hand out
//! a binary of its own or an older one:
//!
//! - generic (the GitHub-built Companion, `NEODESK_GENERIC_SUPPORT`): the
//!   Companion release key, over the release's manifest as it was signed;
//! - embedded (built by the console with its signed config compiled in):
//!   the custom-client key the build compiled in, which is that console's,
//!   and only a manifest of the Companion's own profile.
//!
//! The package is downloaded, its size and SHA-256 checked against the
//! manifest, and installed the way Desktop's updates are (`--update`, or the
//! MSI). Installed Companions on Windows and macOS update; a quick support
//! run, Linux and a Companion with a custom.txt (the generator's old download
//! mode) don't.
//!
//! On macOS the root service (the LaunchDaemon the Companion's window or
//! `--install-service` installs) updates the Companion, as it does Desktop.
//! It doesn't see the heartbeat's answer, which the person's process gets,
//! so it loads the newest manifest of its kind from the API address of its
//! settings itself ([`root_update_base`]: `generic/latest/`, or the
//! profile's `embedded/<profile>/`) and takes it only when it is newer. The
//! same keys check it, so nothing the person can change gets past them. A
//! generic release's dmg or an embedded build's tar.gz is installed the way
//! Desktop's dmg is (`update_from_dmg_as_root`).

#![cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]

use super::release::Version;
use hbb_common::{
    anyhow::anyhow,
    base64::{engine::general_purpose::STANDARD, Engine as _},
    bail,
    serde_json::{json, Value},
    sodiumoxide::crypto::sign::{verify_detached, PublicKey, Signature},
    ResultType,
};
use serde_derive::Deserialize;
use std::sync::Mutex;

/// Public half of the key the Companion's release workflow signs manifests
/// with: the console's `companionreleases.DefaultPublicKey`.
pub(crate) const COMPANION_RELEASE_PUBLIC_KEY: &str = "q/rt2VD4w5uQuSMp4C02Q+dHKfICxbEvsDPHYFPqV34=";

/// The key signed configs and embedded update manifests are checked with
/// (`read_custom_client`). An embedded build compiles its console's in.
const CUSTOM_CLIENT_PUBLIC_KEY: &str = include_str!("../../res/neodesk/custom-client-signing.pub");

/// The generic Companion's own version (0.0.15), which the release workflow
/// sets; the binary otherwise carries Desktop's Cargo version.
const GENERIC_COMPANION_VERSION: Option<&str> = option_env!("NEODESK_COMPANION_VERSION");

/// Keys of an embedded build's signed config: the Companion release it was
/// built at and the profile it belongs to (the console's generator adds
/// them).
pub(crate) const CONFIG_COMPANION_VERSION: &str = "companion-version";
pub(crate) const CONFIG_COMPANION_BUNDLE: &str = "companion-bundle";

/// The sku of a generic release manifest, under the Companion's name and
/// the Support Agent's.
const GENERIC_SKUS: &[&str] = &["neodesk-companion", "neodesk-support"];
/// The sku of an embedded build's update manifest.
const EMBEDDED_SKU: &str = "neodesk-companion-embedded";

/// Where the server keeps the files, below its client API.
const UPDATE_PATH_PREFIX: &str = "/api/companion-update/";
/// The tag that stands for the newest generic release in that path.
const GENERIC_LATEST: &str = "latest";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Generic,
    Embedded,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Generic => "generic",
            Kind::Embedded => "embedded",
        }
    }
}

/// The kind of Companion that updates itself: an installed one, not a quick
/// support run; generic when it is the generic build, embedded when it has a
/// config compiled in that names its profile. Anything else (Desktop, a
/// download-mode Companion with custom.txt, an embedded build from before
/// the profile key) gets none.
pub(crate) fn kind_for(
    installed: bool,
    quick_support: bool,
    generic: bool,
    embedded_config: bool,
    bundle: Option<&str>,
) -> Option<Kind> {
    if !installed || quick_support {
        return None;
    }
    if generic {
        return Some(Kind::Generic);
    }
    if embedded_config && bundle.is_some_and(|b| !b.trim().is_empty()) {
        return Some(Kind::Embedded);
    }
    None
}

/// The kind of this process's Companion; none outside Windows and macOS. A
/// Companion on macOS is installed when it runs from /Applications.
pub fn companion_update_kind() -> Option<Kind> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        kind_for(
            crate::platform::is_installed(),
            crate::onboard::is_quick_support(),
            crate::common::is_generic_support_client(),
            crate::common::has_embedded_support_config(),
            own_bundle().as_deref(),
        )
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

fn hard_setting(key: &str) -> Option<String> {
    hbb_common::config::HARD_SETTINGS
        .read()
        .unwrap()
        .get(key)
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// The profile an embedded build belongs to.
pub(crate) fn own_bundle() -> Option<String> {
    hard_setting(CONFIG_COMPANION_BUNDLE)
}

/// The Companion version this build runs, "" when it doesn't know (it then
/// takes any valid version).
pub(crate) fn running_version(kind: Kind) -> String {
    match kind {
        Kind::Generic => GENERIC_COMPANION_VERSION.unwrap_or("").trim().to_owned(),
        Kind::Embedded => hard_setting(CONFIG_COMPANION_VERSION).unwrap_or_default(),
    }
}

/// Adds the Companion's kind, version and profile to a heartbeat.
pub(crate) fn add_heartbeat_fields(heartbeat: &mut Value) {
    if let Some(kind) = companion_update_kind() {
        heartbeat["companion_kind"] = json!(kind.as_str());
        heartbeat["companion_version"] = json!(running_version(kind));
        if kind == Kind::Embedded {
            heartbeat["companion_bundle"] = json!(own_bundle().unwrap_or_default());
        }
    }
}

/// Where the server says the newest version is.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Hint {
    pub kind: String,
    pub version: String,
    pub base: String,
}

#[derive(Default)]
struct HintState {
    /// A sealed heartbeat answer came.
    answered: bool,
    /// The API address that answered, and its hint.
    api: String,
    hint: Option<Hint>,
}

lazy_static::lazy_static! {
    static ref HINT: Mutex<HintState> = Mutex::new(HintState::default());
}

/// The hint of a sealed heartbeat answer, if it is one for `kind` with a
/// path the server serves updates under.
pub(crate) fn parse_hint(value: Option<&Value>, kind: Kind) -> Option<Hint> {
    let hint: Hint = hbb_common::serde_json::from_value(value?.clone()).ok()?;
    let prefix = format!("{UPDATE_PATH_PREFIX}{}/", kind.as_str());
    let rest = hint.base.strip_prefix(&prefix)?;
    let safe = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    let name = rest.strip_suffix('/')?;
    if hint.kind != kind.as_str() || !safe(name) || Version::parse(&hint.version).is_none() {
        return None;
    }
    Some(hint)
}

/// Notes a sealed heartbeat answer of the server at `api`: its
/// `companion_update`, or that there is none.
pub(crate) fn note_heartbeat_answer(api: &str, update: Option<&Value>) {
    let Some(kind) = companion_update_kind() else {
        return;
    };
    let mut state = HINT.lock().unwrap();
    state.answered = true;
    state.api = api.trim_end_matches('/').to_owned();
    state.hint = parse_hint(update, kind);
}

/// The URL of a file of an update.
pub(crate) fn update_url(api: &str, base: &str, file: &str) -> String {
    format!("{}{}{}", api.trim_end_matches('/'), base, file)
}

/// The package of a checked manifest that this computer installs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub size: u64,
    pub format: String,
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    sku: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    generic: Option<bool>,
    #[serde(default)]
    external_config: Option<bool>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    bundle: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    platform: String,
    #[serde(default)]
    arch: String,
    #[serde(default)]
    format: String,
    sha256: String,
    size: u64,
}

/// x64 and amd64 are x86_64, arm64 is aarch64.
fn normal_arch(arch: &str) -> String {
    match arch.to_ascii_lowercase().as_str() {
        "x64" | "amd64" | "x86_64" => "x86_64".to_owned(),
        "arm64" | "aarch64" => "aarch64".to_owned(),
        other => other.to_owned(),
    }
}

/// The version in a generic package's name
/// (NeoDesk-Companion-0.0.15-x64.msi is 0.0.15).
fn version_in_name(name: &str) -> Option<String> {
    let rest = name
        .strip_prefix("NeoDesk-Companion-")
        .or_else(|| name.strip_prefix("NeoDesk-Support-"))?;
    let end = rest.rfind("-x64.").or_else(|| rest.rfind("-arm64."))?;
    // NeoDesk-Companion-0.0.15-macOS-arm64.dmg, -Linux-x64.tar.gz
    let version = rest[..end]
        .strip_suffix("-macOS")
        .or_else(|| rest[..end].strip_suffix("-Linux"))
        .unwrap_or(&rest[..end]);
    Version::parse(version)?;
    Some(version.to_owned())
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The detached Ed25519 signature `signature` (base64) over `message`.
pub(crate) fn verify_signature(message: &[u8], signature: &[u8], key: &[u8; 32]) -> ResultType<()> {
    let encoded = std::str::from_utf8(signature)
        .map_err(|_| anyhow!("the manifest signature is not text"))?
        .trim();
    let decoded = STANDARD
        .decode(encoded)
        .map_err(|_| anyhow!("the manifest signature is not base64"))?;
    let bytes: [u8; 64] = decoded
        .try_into()
        .map_err(|_| anyhow!("the manifest signature has the wrong length"))?;
    let signature =
        Signature::from_bytes(&bytes).map_err(|_| anyhow!("the manifest signature is invalid"))?;
    hbb_common::sodiumoxide::init().map_err(|_| anyhow!("failed to initialize sodiumoxide"))?;
    if !verify_detached(&signature, message, &PublicKey(*key)) {
        bail!("the manifest signature does not match");
    }
    Ok(())
}

/// A base64 public key as 32 bytes.
pub(crate) fn decode_key(text: &str) -> ResultType<[u8; 32]> {
    let decoded = STANDARD
        .decode(text.trim())
        .map_err(|_| anyhow!("the public key is not base64"))?;
    decoded
        .try_into()
        .map_err(|_| anyhow!("the public key has the wrong length"))
}

/// The key a kind's manifest is checked with.
pub(crate) fn key_for(kind: Kind) -> ResultType<[u8; 32]> {
    match kind {
        Kind::Generic => decode_key(COMPANION_RELEASE_PUBLIC_KEY),
        Kind::Embedded => decode_key(CUSTOM_CLIENT_PUBLIC_KEY),
    }
}

/// Checks a manifest and its signature with `key` and returns the package
/// for this computer (`arch`, `format`), when it is a higher version than
/// `running`:
///
/// - the signature holds over the manifest's bytes;
/// - a generic manifest is a generic Companion release without an external
///   config; an embedded one is an embedded update of the profile `bundle`;
/// - the version is the manifest's (generic: or the one in the package's
///   signed name), and higher than `running` ("" is lower than any);
/// - the package is Windows's, of `arch` and `format`, with a plain name, a
///   SHA-256 and a size.
pub fn verified_package(
    kind: Kind,
    manifest: &[u8],
    signature: &[u8],
    key: &[u8; 32],
    running: &str,
    bundle: Option<&str>,
    arch: &str,
    format: &str,
) -> ResultType<Package> {
    match verified_package_on("windows", kind, manifest, signature, key, running, bundle, arch, format)? {
        Some(package) => Ok(package),
        None => bail!("the update is not newer than {running}"),
    }
}

/// [`verified_package`] for the package of `platform` ("windows" or
/// "macos"). A checked manifest whose version is not higher than `running`
/// is no update (None) instead of an error: the root service of a macOS
/// Companion loads the newest manifest each time, without a hint of the
/// server's.
pub fn verified_package_on(
    platform: &str,
    kind: Kind,
    manifest: &[u8],
    signature: &[u8],
    key: &[u8; 32],
    running: &str,
    bundle: Option<&str>,
    arch: &str,
    format: &str,
) -> ResultType<Option<Package>> {
    verify_signature(manifest, signature, key)?;
    let parsed: Manifest = hbb_common::serde_json::from_slice(manifest)
        .map_err(|e| anyhow!("the manifest is not valid: {e}"))?;
    match kind {
        Kind::Generic => {
            if !GENERIC_SKUS.contains(&parsed.sku.as_str())
                || parsed.generic != Some(true)
                || parsed.external_config != Some(false)
            {
                bail!("the manifest is not one of a generic Companion release");
            }
        }
        Kind::Embedded => {
            let own = bundle.map(str::trim).unwrap_or_default();
            if parsed.sku != EMBEDDED_SKU || parsed.kind != "embedded" {
                bail!("the manifest is not one of an embedded Companion build");
            }
            if own.is_empty() || parsed.bundle != own {
                bail!("the manifest is of another profile");
            }
        }
    }
    let arch = normal_arch(arch);
    let asset = parsed
        .assets
        .iter()
        .find(|a| a.platform == platform && normal_arch(&a.arch) == arch && a.format == format)
        .ok_or_else(|| anyhow!("the update has no {platform} {arch} {format} package"))?;
    if !is_plain_file_name(&asset.name)
        || asset.size == 0
        || asset.sha256.len() != 64
        || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        bail!("the update's package entry is not valid");
    }
    let version = match (parsed.version.as_deref(), kind) {
        (Some(version), _) => version.trim().to_owned(),
        (None, Kind::Generic) => version_in_name(&asset.name)
            .ok_or_else(|| anyhow!("the update names no version"))?,
        (None, Kind::Embedded) => bail!("the update names no version"),
    };
    let new = Version::parse(&version).ok_or_else(|| anyhow!("the update's version is not valid"))?;
    if let Some(current) = Version::parse(running) {
        if new <= current {
            return Ok(None);
        }
    }
    Ok(Some(Package {
        name: asset.name.clone(),
        version,
        sha256: asset.sha256.to_ascii_lowercase(),
        size: asset.size,
        format: asset.format.clone(),
    }))
}

/// Where the root service of a macOS Companion loads its update from, below
/// the API: the newest generic release, or the newest build of the embedded
/// profile. None for an embedded build without a profile that can be part
/// of a path.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn root_update_base(kind: Kind, bundle: Option<&str>) -> Option<String> {
    match kind {
        Kind::Generic => Some(format!("{UPDATE_PATH_PREFIX}generic/{GENERIC_LATEST}/")),
        Kind::Embedded => {
            let bundle = bundle.map(str::trim).filter(|b| is_plain_file_name(b))?;
            Some(format!("{UPDATE_PATH_PREFIX}embedded/{bundle}/"))
        }
    }
}

/// The format of a macOS Companion's package: a generic release's dmg, or
/// the tar.gz with the .app of an embedded build ("portable").
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn macos_format(kind: Kind) -> &'static str {
    match kind {
        Kind::Generic => "dmg",
        Kind::Embedded => "portable",
    }
}

/// The .app in an unpacked embedded build: `<name>.app` in `root` or in its
/// one folder (the build packs `macos-<arch>/<name>.app`), a folder and not
/// a link. None when it isn't there.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn app_in_unpacked(root: &std::path::Path, app_name: &str) -> Option<std::path::PathBuf> {
    let wanted = format!("{app_name}.app");
    let is_real_dir = |p: &std::path::Path| std::fs::symlink_metadata(p).map_or(false, |m| m.is_dir());
    let direct = root.join(&wanted);
    if is_real_dir(&direct) {
        return Some(direct);
    }
    let mut found = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|dir| is_real_dir(dir))
        .map(|dir| dir.join(&wanted))
        .filter(|app| is_real_dir(app));
    let app = found.next()?;
    // Two candidates: neither is taken
    found.next().is_none().then_some(app)
}

/// Looks for an update of this Companion with the server's last hint and
/// installs it. A Companion whose server hasn't answered a sealed heartbeat
/// yet fails, so the schedule tries again; no hint is no update.
#[cfg(target_os = "windows")]
pub(crate) fn check_and_install(kind: Kind) -> ResultType<()> {
    use hbb_common::log;
    let (api, hint) = {
        let state = HINT.lock().unwrap();
        if !state.answered {
            bail!("the server has not answered a sealed heartbeat yet");
        }
        (state.api.clone(), state.hint.clone())
    };
    if kind == Kind::Embedded {
        // What an earlier update unpacked; its install is done by now
        remove_old_staging();
    }
    let Some(hint) = hint else {
        log::debug!("No Companion update.");
        return Ok(());
    };
    let manifest = super::artifact::fetch_update_file(&update_url(&api, &hint.base, "manifest.json"))?;
    let signature = super::artifact::fetch_update_file(&update_url(&api, &hint.base, "manifest.sig"))?;
    let update_msi = kind == Kind::Generic && crate::platform::is_msi_installed().unwrap_or(false);
    let format = match kind {
        Kind::Generic if update_msi => "msi",
        Kind::Generic => "exe",
        Kind::Embedded => "portable",
    };
    let package = verified_package(
        kind,
        &manifest,
        &signature,
        &key_for(kind)?,
        &running_version(kind),
        own_bundle().as_deref(),
        super::current_update_arch(),
        format,
    )?;
    log::info!("Companion update {} found: {}", package.version, package.name);
    let file_path = std::env::temp_dir().join(&package.name);
    super::download::ensure_verified_update_artifact(
        super::download::Source::Server,
        &update_url(&api, &hint.base, &package.name),
        &file_path,
        package.size,
        &package.sha256,
    )?;
    if !super::has_no_active_conns() {
        bail!("a session started during the download; the update waits");
    }
    match kind {
        Kind::Generic => {
            super::update_new_version(update_msi, &package.version, &file_path, &package.sha256);
            Ok(())
        }
        Kind::Embedded => install_embedded(&file_path, &package),
    }
}

/// The folder an embedded update is unpacked into: inside the install
/// folder, which only administrators and the system can write, so nobody can
/// put a file next to the program that is then started as the system.
#[cfg(target_os = "windows")]
fn embedded_staging_dir() -> std::path::PathBuf {
    let (_, path, _, _) = crate::platform::windows::get_install_info();
    std::path::Path::new(&path).join("update")
}

/// Removes a staging folder an earlier update left.
#[cfg(target_os = "windows")]
pub(crate) fn remove_old_staging() {
    let dir = embedded_staging_dir();
    if dir.exists() {
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            hbb_common::log::warn!("Failed to remove {}: {}", dir.display(), e);
        }
    }
}

/// Unpacks an embedded build's zip (checked already) into the staging folder
/// and starts its program with `--update`, which installs it over the
/// installed one as Desktop's updates do.
#[cfg(target_os = "windows")]
fn install_embedded(zip: &std::path::Path, package: &Package) -> ResultType<()> {
    use hbb_common::log;
    // The zip is checked once more after it lies where nobody else writes
    super::download::verify_cached_artifact(zip, package.size, &package.sha256)?;
    let staging = embedded_staging_dir();
    remove_old_staging();
    std::fs::create_dir_all(&staging)?;
    // bsdtar refuses absolute paths and ".." in an archive unless told
    // otherwise
    let tar = std::path::Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned()))
        .join("System32")
        .join("tar.exe");
    let output = std::process::Command::new(tar)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(&staging)
        .output()?;
    super::download::remove_update_file(zip);
    if !output.status.success() {
        remove_old_staging();
        bail!("Failed to unpack the update: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let Some(exe) = find_program(&staging) else {
        remove_old_staging();
        bail!("The update has no program to start");
    };
    let Some(session_id) = crate::platform::get_current_process_session_id() else {
        remove_old_staging();
        bail!("Failed to get the current process session id");
    };
    let handle = crate::platform::launch_privileged_process(session_id, &format!("\"{}\" --update", exe.display()))?;
    if handle.is_null() {
        remove_old_staging();
        bail!("Failed to start the update {}", package.version);
    }
    unsafe {
        winapi::um::handleapi::CloseHandle(handle);
    }
    log::info!("Companion update {} started", package.version);
    Ok(())
}

/// The program in an unpacked build: neodesk.exe, or the app's own name, at
/// most one folder deep.
#[cfg(target_os = "windows")]
fn find_program(root: &std::path::Path) -> Option<std::path::PathBuf> {
    let wanted = [
        "neodesk.exe".to_owned(),
        format!("{}.exe", crate::get_exe_name()).to_lowercase(),
    ];
    let mut dirs = vec![root.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(root) {
        dirs.extend(entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.path()));
    }
    for dir in dirs {
        for name in &wanted {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().to_lowercase() == *name && entry.path().is_file() {
                        return Some(entry.path());
                    }
                }
            }
        }
    }
    None
}

/// The API address the root service loads updates from: the one of its
/// settings, as the heartbeat has it. Empty without a server or for the
/// public one.
#[cfg(target_os = "macos")]
fn root_api() -> String {
    use hbb_common::config::Config;
    let api = crate::common::get_api_server(
        Config::get_option("api-server"),
        Config::get_option("custom-rendezvous-server"),
    );
    if api.is_empty() || crate::is_public(&api) {
        return String::new();
    }
    api.trim_end_matches('/').to_owned()
}

/// Looks for an update of this Companion as the macOS root service and
/// installs it: the newest manifest of its kind from its server, checked as
/// on Windows, the package downloaded into `dir` (a folder only root can
/// write) and installed as root. False without a newer version.
#[cfg(target_os = "macos")]
pub(crate) fn check_and_install_as_root(kind: Kind, dir: &std::path::Path) -> ResultType<bool> {
    use hbb_common::log;
    let api = root_api();
    if api.is_empty() {
        log::info!("[root-update] The Companion has no server to update from.");
        return Ok(false);
    }
    let Some(base) = root_update_base(kind, own_bundle().as_deref()) else {
        bail!("the embedded Companion names no profile");
    };
    let Some(manifest) = super::artifact::fetch_update_file_if_there(&update_url(&api, &base, "manifest.json"))? else {
        log::info!("[root-update] The server has no Companion update.");
        return Ok(false);
    };
    let signature = super::artifact::fetch_update_file(&update_url(&api, &base, "manifest.sig"))?;
    let Some(package) = verified_package_on(
        "macos",
        kind,
        &manifest,
        &signature,
        &key_for(kind)?,
        &running_version(kind),
        own_bundle().as_deref(),
        super::current_update_arch(),
        macos_format(kind),
    )?
    else {
        log::info!("[root-update] The Companion runs the newest version.");
        return Ok(false);
    };
    log::info!("[root-update] Companion update {} found: {}", package.version, package.name);
    let file_path = dir.join(&package.name);
    super::download::ensure_verified_update_artifact(
        super::download::Source::Server,
        &update_url(&api, &base, &package.name),
        &file_path,
        package.size,
        &package.sha256,
    )?;
    if !super::has_no_active_conns_ipc() {
        bail!("[root-update] a session started during the download; the update waits");
    }
    let path = file_path.to_string_lossy();
    match kind {
        Kind::Generic => crate::platform::update_companion_as_root(&path, false)?,
        Kind::Embedded => crate::platform::update_companion_as_root(&path, true)?,
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
