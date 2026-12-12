use super::*;
use hbb_common::{anyhow, platform::linux::DISTRO};
use scrap::{
    is_cursor_embedded, set_map_err,
    wayland::pipewire::{fill_displays, try_fix_logical_size},
    Display, Frame, TraitCapturer, WaylandCapturer,
};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

mod portal_setup;
use portal_setup::{PendingSetup, Setup};

use crate::{
    client::{
        SCRAP_OTHER_VERSION_OR_X11_REQUIRED, SCRAP_UBUNTU_HIGHER_REQUIRED,
        SCRAP_XDP_PORTAL_UNAVAILABLE,
    },
    platform::linux::is_x11,
};

lazy_static::lazy_static! {
    static ref CAP_DISPLAY_INFO: RwLock<HashMap<usize, CapDisplayInfo>> = RwLock::new(HashMap::new());
    static ref PORTAL_SETUP: Mutex<PendingSetup> = Default::default();
    static ref PORTAL_CLEAR: hbb_common::tokio::sync::Mutex<()> = Default::default();
    static ref CAPTURE_GENERATION: AtomicU64 = AtomicU64::new(0);
    static ref LOG_SCRAP_COUNT: Mutex<u32> = Mutex::new(0);
    static ref ACTIVE_DISPLAY_COUNT: RwLock<usize> = RwLock::new(0);
}

pub fn init() {
    set_map_err(map_err_scrap);
}

pub(super) fn increment_active_display_count() -> usize {
    let mut count = ACTIVE_DISPLAY_COUNT.write().unwrap();
    *count += 1;
    *count
}

pub(super) fn decrement_active_display_count() -> usize {
    let mut count = ACTIVE_DISPLAY_COUNT.write().unwrap();
    if *count > 0 {
        *count -= 1;
    }
    *count
}

fn map_err_scrap(err: String) -> io::Error {
    // to-do: Handle error better, do not restart server
    if err.starts_with("Did not receive a reply") {
        log::error!("Fatal pipewire error, {}", &err);
        std::process::exit(-1);
    }

    if DISTRO.name.to_uppercase() == "Ubuntu".to_uppercase() {
        if DISTRO.version_id < "21".to_owned() {
            io::Error::new(io::ErrorKind::Other, SCRAP_UBUNTU_HIGHER_REQUIRED)
        } else {
            try_log(&err);
            io::Error::new(io::ErrorKind::Other, err)
        }
    } else {
        try_log(&err);
        let err_lower = err.to_ascii_lowercase();
        if err_lower.contains("org.freedesktop.portal")
            || err_lower.contains("dbus")
            || err_lower.contains("d-bus")
        {
            // The portal D-Bus interface is unreachable. This typically means
            // xdg-desktop-portal has crashed... for more info, see: Issue #12897
            io::Error::new(io::ErrorKind::Other, SCRAP_XDP_PORTAL_UNAVAILABLE)
        } else if err_lower.contains("pipewire") {
            io::Error::new(io::ErrorKind::Other, SCRAP_OTHER_VERSION_OR_X11_REQUIRED)
        } else {
            // Unclassified, so say what failed: "x11 expected" sent users off to switch to X11
            // for faults X11 does not fix (#16829).
            io::Error::new(io::ErrorKind::Other, err)
        }
    }
}

fn try_log(err: &String) {
    let mut lock_count = LOG_SCRAP_COUNT.lock().unwrap();
    if *lock_count >= 1000000 {
        return;
    }
    if *lock_count % 10000 == 0 {
        log::error!("Failed scrap {}", err);
    }
    *lock_count += 1;
}

struct CapturerLease {
    recorder: Option<WaylandCapturer>,
    slot: Arc<Mutex<Option<WaylandCapturer>>>,
    generation: u64,
}

impl Drop for CapturerLease {
    fn drop(&mut self) {
        *self.slot.lock().unwrap() = self.recorder.take();
    }
}

impl TraitCapturer for CapturerLease {
    fn frame<'a>(&'a mut self, timeout: std::time::Duration) -> std::io::Result<Frame<'a>> {
        if self.generation != CAPTURE_GENERATION.load(Ordering::Acquire) {
            return Err(io::Error::other("The screen selection changed"));
        }
        let result = self.recorder.as_mut().unwrap().frame(timeout);
        if let Err(error) = &result {
            if error.kind() != io::ErrorKind::WouldBlock {
                let mut displays = CAP_DISPLAY_INFO.write().unwrap();
                if self.generation == CAPTURE_GENERATION.load(Ordering::Acquire) {
                    // Renumbering just one display would mix indices from two
                    // layouts. Retire this snapshot and reopen it as a unit.
                    retire_capturers(&mut displays);
                }
            }
        }
        result
    }
}

struct CapDisplayInfo {
    rects: Vec<((i32, i32), usize, usize)>,
    displays: Vec<DisplayInfo>,
    num: usize,
    primary: usize,
    current: usize,
    capturer: Arc<Mutex<Option<WaylandCapturer>>>,
}

/// Uinput desktop rect from the DRM display list, for a login screen where no compositor can be
/// asked. `(minx, maxx, miny, maxy)`, in delivered-orientation physical pixels (a rotated
/// output counts transposed, matching its frames): no compositor here applied a scale, so
/// unlike `desktop_rect_of` there is no logical size to handle.
#[cfg(feature = "drm")]
fn drm_desktop_rect_for_uinput() -> Option<(i32, i32, i32, i32)> {
    let displays = super::drm_capturer::get_display_infos()?;
    if displays.is_empty() {
        return None;
    }
    let minx = displays.iter().map(|d| d.x).min()?;
    let miny = displays.iter().map(|d| d.y).min()?;
    let maxx = displays.iter().map(|d| d.x + d.width).max()?;
    let maxy = displays.iter().map(|d| d.y + d.height).max()?;
    if maxx <= minx || maxy <= miny {
        return None;
    }
    Some((minx, maxx, miny, maxy))
}

/// Set the uinput absolute-pointer range to the whole logical desktop so the compositor maps
/// injected coordinates 1:1 instead of stretching a single-monitor range across all outputs. The
/// PipeWire path does this inline in `check_init`; the DRM path bypasses check_init so it must do it
/// too, otherwise on a multi-monitor host the injected pointer lands on the wrong output — and the
/// hardware cursor, which lives on whichever CRTC the pointer is over, never appears on the captured
/// CRTC (the "cursor not visible" symptom). Reads the layout from the Wayland outputs, so it is
/// independent of the capture backend.
///
/// This is the DRM path's single copy of what `check_init` does inline for PipeWire, and it does the
/// same three things, for the same reasons:
///
/// - drops the cached Wayland layout first, because it can predate compositor changes made while no
///   session was active (rustdesk#15601), and on the hotplug path it is stale by definition;
/// - bounds the IPC wait, because `uinput::client::set_resolution` reads its reply with no timeout of
///   its own, so a hung uinput socket would otherwise block every video-service start on this branch
///   and wedge the hotplug worker inside `rt.block_on`, leaving `UINPUT_REFRESH_BUSY` latched true so
///   that every later hotplug refresh is silently skipped for the process lifetime;
/// - records the applied rect and snapshots the per-display layout baseline, which is what arms the
///   #15601 drift remap. Without it the remap never activates on the DRM path at all.
///
/// It stays a separate copy rather than being folded into `check_init` because `check_init` ships in
/// every Linux build and this feature must not change the drm-off one by so much as a line.
#[cfg(feature = "drm")]
pub(super) async fn update_uinput_resolution() {
    if !crate::input_service::wayland_use_uinput() {
        return;
    }
    // Compositor first at a login screen too: a greeter runs one, and the hbb_common socket
    // fallback reaches it with no environment variables. The DRM union is the fallback, and it is
    // a real loss to land there on a multi-monitor host: DRM has no origins, so its union rect
    // mis-maps the pointer whenever the compositor arranged the outputs side by side.
    //
    // Off the executor: the compositor query can block for the socket probe deadline, and this
    // runs on current-thread runtimes (session init and the hotplug worker). The layout baseline
    // is computed in the SAME task: a failed lookup is not cached, so asking for the rects
    // afterwards would rerun the whole socket probe synchronously.
    //
    // The generation read before the rect is computed labels the range for the DRM cursor
    // calibration; the raw DRM union below is no compositor layout and is labelled with none.
    let gen = scrap::wayland::display::wayland_snapshot_generation();
    let (rect, layout) = match hbb_common::tokio::task::spawn_blocking(|| {
        scrap::wayland::display::clear_wayland_displays_cache();
        match scrap::wayland::display::get_desktop_rect_for_uinput() {
            // The lookup above just cached the displays, so the rects come from that snapshot.
            Some(rect) => Some((
                rect,
                scrap::wayland::display::get_display_rects_for_uinput(),
            )),
            // Raw DRM union: there is no compositor layout to baseline. Empty keeps the #15601
            // remap inactive, which is right when the origins are unknown anyway.
            None => drm_desktop_rect_for_uinput().map(|rect| (rect, Vec::new())),
        }
    })
    .await
    {
        Ok(Some(pair)) => pair,
        Ok(None) => {
            log::warn!("Failed to get desktop rect for uinput");
            return;
        }
        Err(err) => {
            log::warn!("The desktop rect probe task failed: {err}");
            return;
        }
    };
    let gen = super::display_service::input_map_label(gen, !layout.is_empty());
    // Re-snapshot the baseline on every call: this runs at session init and after every hotplug, and
    // the baseline is what the client's coordinates are measured against.
    let snapshot_layout = move || {
        super::display_service::set_wayland_layout_baseline(layout.clone());
    };
    // Reprogram the device only when the range actually changes. A display stuck in a rebuild loop
    // calls this about once a second, and reapplying an identical range is an IPC roundtrip plus a
    // uinput device reconfiguration under a user who may be at the console.
    let job = move |rt: &tokio::runtime::Runtime| {
        if super::display_service::wayland_uinput_rect() == Some(rect) {
            super::display_service::note_input_map_ready(gen);
            snapshot_layout();
            return;
        }
        let (minx, maxx, miny, maxy) = rect;
        log::info!("update mouse resolution: ({minx}, {maxx}), ({miny}, {maxy})");
        super::display_service::note_input_map_unknown();
        match rt.block_on(async {
            timeout(
                3_000,
                input_service::update_mouse_resolution(minx, maxx, miny, maxy),
            )
            .await
        }) {
            // Record the rect only after a successful apply, so a transient failure is retried on
            // the next call instead of being remembered as applied.
            Ok(Ok(())) => {
                super::display_service::set_wayland_uinput_rect(rect);
                super::display_service::note_input_map_adopted(gen);
                snapshot_layout();
            }
            Ok(Err(err)) => log::error!("Failed to update mouse resolution: {}", err),
            Err(err) => log::error!("Failed to update mouse resolution: {}", err),
        }
    };
    if super::display_service::run_uinput_apply(job).await.is_err() {
        hbb_common::throttled_log!(
            super::display_service::UINPUT_APPLY_LOG_INTERVAL,
            error,
            "Failed to update mouse resolution: the uinput apply thread is gone"
        );
    }
}

#[tokio::main(flavor = "current_thread")]
pub(super) async fn ensure_inited() -> ResultType<()> {
    // DRM/KMS capture (opt-in): the root service owns the reader and the capturer self-inits over
    // IPC, so there is no PipeWire recorder to initialize here. But we still must set the uinput
    // desktop rect (check_init does this on the PipeWire path, and the DRM path skips check_init).
    #[cfg(feature = "drm")]
    if super::drm_capturer::is_available_cached() {
        update_uinput_resolution().await;
        return Ok(());
    }
    check_init().await
}

fn portal_capture_ready() -> bool {
    PORTAL_SETUP.lock().unwrap().accepts_new_logins()
        && matches!(CAP_DISPLAY_INFO.try_read(), Ok(map) if !map.is_empty())
}

pub(super) fn is_inited() -> Option<Message> {
    if is_x11() {
        None
    } else {
        #[cfg(feature = "drm")]
        if super::drm_capturer::is_available_cached() {
            return None;
        }
        if !portal_capture_ready() {
            let mut msg_out = Message::new();
            let res = MessageBox {
                msgtype: "nook-nocancel-hasclose".to_owned(),
                title: "Wayland".to_owned(),
                text: "Please Select the screen to be shared(Operate on the peer side).".to_owned(),
                link: "".to_owned(),
                ..Default::default()
            };
            msg_out.set_message_box(res);
            Some(msg_out)
        } else {
            None
        }
    }
}

// A restored portal normally starts without a picker. If the portal prompts anyway,
// send the usual hint after allowing the capture time to start.
const SELECT_SCREEN_MSG_DELAY_MS: u64 = 3_000;

pub(super) fn is_inited_msg_delay_ms() -> u64 {
    if crate::is_server() && scrap::wayland::pipewire::has_restore_token() {
        SELECT_SCREEN_MSG_DELAY_MS
    } else {
        0
    }
}

pub(super) async fn check_init() -> ResultType<()> {
    if is_x11() {
        return Ok(());
    }
    let pending = PORTAL_SETUP.lock().unwrap().start_or_join(
        || matches!(CAP_DISPLAY_INFO.try_read(), Ok(map) if !map.is_empty()),
        initialise_portal_capture,
    )?;
    if let Some(pending) = pending {
        pending.wait().await?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn initialise_portal_capture(setup: &Setup) -> ResultType<()> {
    prepare_portal_input().await;
    init_displays(setup)
}

async fn prepare_portal_input() {
    if crate::input_service::wayland_use_uinput() {
        // The cached layout may predate compositor changes made while no session
        // was active, https://github.com/rustdesk/rustdesk/issues/15601
        // Read before the rect: an apply that races a layout move is recorded under the
        // older generation, which only streams built before the move measure under.
        #[cfg(feature = "drm")]
        let gen = scrap::wayland::display::wayland_snapshot_generation();
        scrap::wayland::display::clear_wayland_displays_cache();
        if let Some((minx, maxx, miny, maxy)) =
            scrap::wayland::display::get_desktop_rect_for_uinput()
        {
            log::info!(
                "update mouse resolution: ({}, {}), ({}, {})",
                minx,
                maxx,
                miny,
                maxy
            );
            // A display that falls back to PipeWire in a DRM session runs this apply
            // too: it goes through the uinput apply thread, in turn with the DRM paths.
            #[cfg(feature = "drm")]
            if crate::platform::linux::drm_capture_enabled() {
                let job = move |rt: &tokio::runtime::Runtime| {
                    super::display_service::note_input_map_unknown();
                    match rt.block_on(async {
                        timeout(
                            3_000,
                            input_service::update_mouse_resolution(minx, maxx, miny, maxy),
                        )
                        .await
                    }) {
                        Ok(Ok(())) => {
                            super::display_service::set_wayland_uinput_rect((
                                minx, maxx, miny, maxy,
                            ));
                            super::display_service::note_input_map_adopted(gen);
                            // Snapshot the per-display layout the client's coordinates
                            // will be based on, so the mouse path can correct them if
                            // the compositor moves a monitor mid-session.
                            super::display_service::set_wayland_layout_baseline(
                                scrap::wayland::display::get_display_rects_for_uinput(),
                            );
                        }
                        Ok(Err(err)) => {
                            log::error!("Failed to update mouse resolution: {}", err)
                        }
                        Err(err) => log::error!("Failed to update mouse resolution: {}", err),
                    }
                };
                if super::display_service::run_uinput_apply(job).await.is_err() {
                    hbb_common::throttled_log!(
                        super::display_service::UINPUT_APPLY_LOG_INTERVAL,
                        error,
                        "Failed to update mouse resolution: the uinput apply thread is gone"
                    );
                }
            } else {
                // allow-drm-capture off: the not(drm) apply below, kept in step with it.
                match timeout(
                    3_000,
                    input_service::update_mouse_resolution(minx, maxx, miny, maxy),
                )
                .await
                {
                    Ok(Ok(())) => {
                        super::display_service::set_wayland_uinput_rect((minx, maxx, miny, maxy));
                        super::display_service::set_wayland_layout_baseline(
                            scrap::wayland::display::get_display_rects_for_uinput(),
                        );
                    }
                    Ok(Err(err)) => {
                        log::error!("Failed to update mouse resolution: {}", err)
                    }
                    Err(err) => log::error!("Failed to update mouse resolution: {}", err),
                }
            }
            // Bound the IPC wait like the periodic refresh does, so a hung
            // response can't stall session init.
            #[cfg(not(feature = "drm"))]
            match timeout(
                3_000,
                input_service::update_mouse_resolution(minx, maxx, miny, maxy),
            )
            .await
            {
                Ok(Ok(())) => {
                    super::display_service::set_wayland_uinput_rect((minx, maxx, miny, maxy));
                    // Snapshot the per-display layout the client's coordinates
                    // will be based on, so the mouse path can correct them if
                    // the compositor moves a monitor mid-session.
                    super::display_service::set_wayland_layout_baseline(
                        scrap::wayland::display::get_display_rects_for_uinput(),
                    );
                }
                Ok(Err(err)) => log::error!("Failed to update mouse resolution: {}", err),
                Err(err) => log::error!("Failed to update mouse resolution: {}", err),
            }
        } else {
            log::warn!("Failed to get desktop rect for uinput");
        }
    }
}

fn init_displays(setup: &Setup) -> ResultType<()> {
    let mut displays = CAP_DISPLAY_INFO.write().unwrap();
    if !displays.is_empty() {
        return Ok(());
    }
    let result = initialise_cap_map(setup, &mut displays);
    if result.is_err() {
        scrap::wayland::pipewire::cancel_pending_session();
    }
    result
}

fn prepare_capture_set<T>(
    len: usize,
    open: impl FnMut(usize) -> ResultType<T>,
    publish: impl FnOnce(Vec<T>) -> ResultType<()>,
) -> ResultType<()> {
    let recorders = (0..len).map(open).collect::<ResultType<Vec<_>>>()?;
    publish(recorders)
}

fn initialise_cap_map(setup: &Setup, lock: &mut HashMap<usize, CapDisplayInfo>) -> ResultType<()> {
    let mut all = Display::all_wayland_until_cancelled(&setup.cancelled)?;
    log::debug!("Initializing displays with fill_displays()");
    {
        let temp_mouse_move_handle = input_service::TemporaryMouseMoveHandle::new();
        let move_mouse_to = |x, y| temp_mouse_move_handle.move_mouse_to(x, y);
        fill_displays(
            move_mouse_to,
            crate::get_cursor_pos,
            &mut all,
            &setup.cancelled,
        )?;
    }
    log::debug!("Attempting to fix logical size with try_fix_logical_size()");
    try_fix_logical_size(&mut all);
    let num = all.len();
    let primary = super::display_service::get_primary_2(&all);
    let mut rects: Vec<((i32, i32), usize, usize)> = Vec::new();
    for d in &all {
        rects.push((d.origin(), d.width(), d.height()));
    }

    log::debug!(
        "#displays={}, primary={}, rects: {:?}, cpus={}/{}",
        num,
        primary,
        rects,
        num_cpus::get_physical(),
        num_cpus::get()
    );
    if all.is_empty() {
        bail!("The desktop portal did not return any displays");
    }
    let mut displays = super::display_service::describe_displays(&all);
    for display in &mut displays {
        display.cursor_embedded = is_cursor_embedded();
    }
    prepare_capture_set(
        all.len(),
        |idx| {
            if setup.cancelled.load(Ordering::Acquire) {
                bail!("The screen selection request was cancelled");
            }
            let Display::WAYLAND(display) = &all[idx] else {
                bail!("Expected a Wayland display at index {idx}");
            };
            WaylandCapturer::new(display.clone())
                .with_context(|| format!("Failed to create capturer for display {idx}"))
        },
        |capturers| {
            setup.publish(|| {
                *lock = capturers
                    .into_iter()
                    .enumerate()
                    .map(|(idx, capturer)| {
                        let info = CapDisplayInfo {
                            rects: rects.clone(),
                            displays: displays.clone(),
                            num,
                            primary,
                            current: idx,
                            capturer: Arc::new(Mutex::new(Some(capturer))),
                        };
                        (idx, info)
                    })
                    .collect();
                super::display_service::publish_sync_displays(&displays);
            })
        },
    )?;
    scrap::wayland::pipewire::save_approved_selection();
    Ok(())
}

#[test]
fn failure_opening_the_second_recorder_does_not_publish_the_first() {
    let mut recording = Vec::new();
    let result = prepare_capture_set(
        2,
        |index| {
            if index == 1 {
                bail!("second recorder failed to negotiate");
            }
            Ok(index)
        },
        |recorders| {
            recording = recorders;
            Ok(())
        },
    );
    assert!(result.unwrap_err().to_string().contains("second recorder"));
    assert!(recording.is_empty());
}

pub(super) async fn get_displays_and_primary() -> ResultType<(Vec<DisplayInfo>, usize)> {
    #[cfg(feature = "drm")]
    if super::drm_capturer::is_available_cached() {
        // This function runs once per login (update_get_sync_displays_on_login is its only
        // caller), and login is the moment the client is PROMISED a display list -- so refresh
        // that list over a live `_drm` handshake first. The service wakes sleeping displays and
        // answers with the settled truth, which is what makes an unattended box with an idled,
        // DISABLED panel connectable at all: the cached list would either omit the panel (probed
        // while asleep) or advertise a display with no scanout behind it (probed while awake), and
        // either way the wake then firing inside the capture handshake would change the list the
        // client had already been given. Properly async, so the executor is never blocked; on any
        // failure the cache serves as before.
        super::drm_capturer::refresh_displays_for_login().await;
        let snapshot = hbb_common::tokio::task::spawn_blocking(
            super::drm_capturer::get_display_infos_and_primary,
        )
        .await
        .map_err(|err| anyhow::anyhow!("Wayland display probe task failed: {err}"))?;
        if let Some(snapshot) = snapshot {
            return Ok(snapshot);
        }
    }
    check_init().await?;
    hbb_common::tokio::task::spawn_blocking(|| {
        // Keep one read guard so clear/reinitialization cannot split these across cache snapshots.
        let cap_map = CAP_DISPLAY_INFO.read().unwrap();
        if !PORTAL_SETUP.lock().unwrap().accepts_new_logins() {
            bail!("The current screen selection is being cleared");
        }
        if let Some(info) = cap_map.values().next() {
            Ok((info.displays.clone(), info.primary))
        } else {
            bail!("Failed to get capturer display info");
        }
    })
    .await
    .map_err(|err| anyhow::anyhow!("Wayland display info task failed: {err}"))?
}

pub fn clear() {
    if is_x11() {
        return;
    }
    // The DRM path augments its geometry from the compositor's Wayland outputs (logical origin +
    // scale), which scrap caches process-wide. The PipeWire path clears that cache on session close,
    // but the DRM path opens no PipeWire session, so without this it would keep matching DRM outputs
    // against STALE geometry after a monitor hotplug/rotation/scale change. Invalidate it on teardown
    // so the next session re-reads fresh geometry (lazily, on the next enumeration) and self-heals.
    #[cfg(feature = "drm")]
    if super::drm_capturer::is_available_cached() {
        scrap::wayland::display::clear_wayland_displays_cache();
    }
    // NOTE: intentionally do NOT reset the DRM probe cache here. `clear()` runs on every capturer
    // teardown (which happens on each video-service restart), and re-probing `_drm` from the async
    // enumeration path blocks the executor long enough to trip "deadline has elapsed" and spiral
    // into a restart loop. DRM availability is fixed at service start, so the cache stays valid.
    let mut write_lock = CAP_DISPLAY_INFO.write().unwrap();
    retire_capturers(&mut write_lock);
}

fn retire_capturers(displays: &mut HashMap<usize, CapDisplayInfo>) {
    if displays.is_empty() {
        return;
    }
    CAPTURE_GENERATION.fetch_add(1, Ordering::AcqRel);
    displays.clear();
    #[cfg(feature = "drm")]
    if super::drm_capturer::is_available_cached() {
        return;
    }
    super::display_service::retire_wayland_displays();
}

#[test]
fn retiring_a_selection_removes_its_displays_and_stops_an_active_lease() {
    let slot = Arc::new(Mutex::new(None));
    let mut lease = CapturerLease {
        recorder: None,
        slot: slot.clone(),
        generation: CAPTURE_GENERATION.load(Ordering::Acquire),
    };
    let mut displays = HashMap::from([(
        0,
        CapDisplayInfo {
            rects: Vec::new(),
            displays: Vec::new(),
            num: 1,
            primary: 0,
            current: 0,
            capturer: slot,
        },
    )]);
    retire_capturers(&mut displays);
    assert!(displays.is_empty());
    assert!(matches!(lease.frame(std::time::Duration::ZERO), Err(error)
        if error.to_string() == "The screen selection changed"));
}

pub(crate) async fn clear_portal_selection() -> ResultType<()> {
    let _clear = PORTAL_CLEAR.lock().await;
    PORTAL_SETUP.lock().unwrap().begin_clear();
    let result = hbb_common::tokio::task::spawn_blocking(|| {
        let mut displays = CAP_DISPLAY_INFO.write().unwrap();
        retire_capturers(&mut displays);
        scrap::wayland::pipewire::close_session_and_clear_token()
    })
    .await;
    PORTAL_SETUP.lock().unwrap().finish_clear();
    result?
}

#[derive(Default)]
struct IdleClose {
    running: bool,
    pending: bool,
}

impl IdleClose {
    fn request(&mut self) -> bool {
        self.pending = true;
        if self.running {
            return false;
        }
        self.running = true;
        true
    }

    fn next(&mut self) -> bool {
        if self.pending {
            self.pending = false;
            true
        } else {
            self.running = false;
            false
        }
    }
}

fn run_idle_closer(state: &Mutex<IdleClose>, close_if_idle: impl Fn()) {
    loop {
        if !state.lock().unwrap().next() {
            break;
        }
        close_if_idle();
    }
}

/// A disconnect while a close is already finishing still needs an idle check.
pub(super) fn try_close_portal_session() {
    static CLOSER: Mutex<IdleClose> = Mutex::new(IdleClose {
        running: false,
        pending: false,
    });
    let mut closer = CLOSER.lock().unwrap();
    if !closer.request() {
        return;
    }
    match std::thread::Builder::new()
        .name("portal-session-close".into())
        .spawn(|| {
            run_idle_closer(&CLOSER, || {
                let mut displays = CAP_DISPLAY_INFO.write().unwrap();
                let closed = scrap::wayland::pipewire::try_close_session(|| {
                    !AUTHED_CONNS.lock().unwrap().iter().any(|conn| {
                        matches!(
                            conn.conn_type,
                            AuthConnType::Remote | AuthConnType::ViewCamera
                        )
                    })
                });
                if closed {
                    retire_capturers(&mut displays);
                }
            })
        }) {
        Ok(_) => {}
        Err(err) => {
            closer.running = false;
            hbb_common::throttled_log!(
                std::time::Duration::from_secs(60),
                error,
                "Failed to spawn the portal session close: {}",
                err
            );
        }
    }
}

#[test]
fn the_idle_closer_checks_again_when_the_last_login_leaves_during_a_close() {
    use std::cell::Cell;
    let state: Mutex<IdleClose> = Default::default();
    let passes = Cell::new(0);
    assert!(state.lock().unwrap().request());
    run_idle_closer(&state, || {
        passes.set(passes.get() + 1);
        if passes.get() == 1 {
            assert!(!state.lock().unwrap().request());
        }
    });
    assert_eq!(passes.get(), 2);
}

/// Initialize the PipeWire/portal capture path from the plain (sync) video thread, so a DRM display
/// that cannot be captured can fall through to PipeWire for THAT display. `ensure_inited` short-circuits
/// to the DRM branch whenever DRM is globally available, so it never runs `check_init`; this helper
/// drives the same async portal ScreenCast init directly (mirroring `ensure_inited`'s pattern). Needed
/// because `is_available()` is a GLOBAL verdict — it stays true for the still-working DRM outputs — so
/// without a per-display fallback a single failed/demoted DRM display would restart-loop the video
/// service instead of degrading to PipeWire only for itself.
#[cfg(feature = "drm")]
#[tokio::main(flavor = "current_thread")]
async fn ensure_pipewire_inited() -> ResultType<()> {
    check_init().await
}

pub(super) fn get_capturer_for_display(
    display_idx: usize,
) -> ResultType<super::video_service::CapturerInfo> {
    if is_x11() {
        bail!("Do not call this function if not wayland");
    }
    // DRM/KMS capture path: build the capturer straight from the service `_drm` stream, bypassing
    // the PipeWire CAP_DISPLAY_INFO machinery entirely. `is_available()` is a GLOBAL verdict, so a
    // per-display DRM failure (an ungrabbable/demoted CRTC, or — after the phase-2 split — a
    // render-node-absent seat or a convert failure on the unprivileged side) must NOT propagate out
    // and restart-loop this per-display video service. Instead fall THROUGH to PipeWire for just this
    // display; the other DRM outputs keep streaming over DRM.
    // Like the login, this gate keeps the probing form on purpose: it runs on the video thread,
    // not an async executor, and it is the capture-build path, so a definitive verdict is worth
    // seconds here. With the login it is what makes a cold cache recoverable -- warm_availability
    // gives up after its attempts, so if EVERY gate were cache-only a --server that started
    // before the root service would never see DRM again for the rest of its life.
    #[cfg(feature = "drm")]
    if super::drm_capturer::is_available() {
        match super::drm_capturer::get_capturer_info(display_idx) {
            Ok(info) => return Ok(info),
            Err(e) => {
                log::warn!(
                    "drm capturer for display {} unavailable ({:#}); falling back to PipeWire",
                    display_idx,
                    e
                );
                ensure_pipewire_inited()?;
            }
        }
    }
    // Resolved BEFORE the read guard below, deliberately. `get_display_infos` runs
    // `augment_with_wayland_geometry`, which is a compositor output roundtrip, and `clear()` takes
    // the WRITE guard on every capturer teardown -- which is exactly what is happening when a DRM
    // display is demoted or flapping, i.e. precisely when this path runs. Holding the read guard
    // across that roundtrip would stall every concurrent teardown for its duration, and the value
    // does not depend on anything inside the guard.
    #[cfg(feature = "drm")]
    let drm_advertised = if super::drm_capturer::is_available_cached() {
        match super::drm_capturer::get_display_infos() {
            Some(list) => Some((list.get(display_idx).cloned(), list.len() == 1)),
            None => Some((None, false)),
        }
    } else {
        None
    };
    let cap_map = CAP_DISPLAY_INFO.read().unwrap();
    // DRM and PipeWire do not share an index space. Serve the exact
    // PipeWire entry for this index and keep its recorder exclusively leased
    // to the video thread until that thread finishes.
    if let Some(cap_display_info) = cap_map.get(&display_idx) {
        let rect = cap_display_info.rects[cap_display_info.current];
        // Reaching here with DRM active means get_capturer_info bailed (a demoted display) and
        // we fell through to PipeWire. Serve this stream ONLY if its rect matches the
        // geometry we advertised for this index. The portal typically exposes one whole-desktop
        // stream, so on a multi-monitor host that rect is the FULL desktop while the advertised DRM
        // geometry is a single connector -> serving it would stretch the frame and offset all
        // input. Bail instead; get_display_infos advertised the display offline, so the client
        // re-enumerates against a consistent list. A single-display host matches (whole-desktop ==
        // that display) and is served normally. On a pure-PipeWire host is_available() is false and
        // this guard is skipped, preserving upstream behavior exactly.
        #[cfg(feature = "drm")]
        if let Some((advertised, single_display)) = drm_advertised {
            if let Some(advertised) = advertised {
                // BOTH SIDES ARE PHYSICAL, so compare them raw. Traced rather than assumed,
                // because it was twice "corrected" to a scale conversion that broke it:
                // `rect` is built above from `Display::width()/height()`, and the WAYLAND
                // variant of those returns `physical_width()/physical_height()`
                // (scrap `common/wayland.rs`), i.e. `PipeWireCapturable.physical_size`.
                // `try_fix_logical_size` only repairs the capturable's SEPARATE
                // `logical_size` field and never touches `physical_size`, so the rect is not
                // logical. The advertised DRM geometry is physical too, in DELIVERED
                // orientation: `augment_with_wayland_geometry` transposes width/height for a
                // 90/270 output (rustdesk#15886). Whether the portal's caps arrive rotated
                // is UNMEASURED on a rotated display (pipewiresrc does not apply
                // SPA_META_VideoTransform), so the size half accepts either orientation
                // rather than gambling a permanent offline on one of them. Dividing a side
                // by the scale would still be wrong: logical against physical.
                //
                // The size check is what tells one connector apart from the whole-desktop
                // rect the portal usually exposes. It is skipped only when BOTH sides say
                // there is a single display -- the DRM list has one entry and the PipeWire
                // map has one -- because only then is "the whole-desktop stream IS this
                // display" true by construction. (The portal can report a different physical
                // size for a Full Workspace selection than the connector's mode, which is why
                // that case needs the carve-out at all.) The DRM count alone is not enough:
                // a monitor on a card the service cannot open is missing from the DRM list
                // while the compositor still drives it.
                let single_display = single_display && cap_display_info.num == 1;
                // Exact orientation only: a transposed stream would be encoded at the
                // PipeWire dimensions while the client keeps the advertised (rotated) ones,
                // and no wayland path ever reconciles the two, so every frame would be
                // rejected client-side. Falling into the bail instead advertises the display
                // offline, which the client recovers from by re-enumerating.
                let size_matches =
                    advertised.width as usize == rect.1 && advertised.height as usize == rect.2;
                let transposed =
                    advertised.width as usize == rect.2 && advertised.height as usize == rect.1;
                // The single-display carve-out forgives a size DIFFERENCE (a Full Workspace
                // stream may report the workspace, not the mode), but never a transposed
                // pair: that is the same served-vs-advertised orientation split as above,
                // and it blanks the client the same way.
                let consistent = advertised.x == rect.0 .0
                    && advertised.y == rect.0 .1
                    && (size_matches || (single_display && !transposed));
                if !consistent {
                    // Recorded so the lone-display carve-out in `mark_demoted_displays` makes
                    // the "advertised offline" below true for a single display too, instead of
                    // restart-looping against a stream nothing can serve.
                    super::drm_capturer::mark_fallback_rejected(display_idx);
                    bail!(
                            "drm display {} demoted with no geometry-consistent PipeWire stream{} (advertised {}x{}+{}+{} vs stream {}x{}+{}+{}); advertised offline",
                            display_idx,
                            if transposed {
                                " - stream is transposed vs advertised"
                            } else {
                                ""
                            },
                            advertised.width,
                            advertised.height,
                            advertised.x,
                            advertised.y,
                            rect.1,
                            rect.2,
                            rect.0 .0,
                            rect.0 .1
                        );
                }
            }
        }
        let recorder = cap_display_info
            .capturer
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| anyhow::anyhow!("The recorder for display {display_idx} is in use"))?;
        Ok(super::video_service::CapturerInfo {
            origin: rect.0,
            width: rect.1,
            height: rect.2,
            ndisplay: cap_display_info.num,
            current: cap_display_info.current,
            privacy_mode_id: 0,
            _capturer_privacy_mode_id: 0,
            capturer: Box::new(CapturerLease {
                recorder: Some(recorder),
                slot: cap_display_info.capturer.clone(),
                generation: CAPTURE_GENERATION.load(Ordering::Acquire),
            }),
        })
    } else {
        bail!(
            "Failed to get capturer display info for display {}",
            display_idx
        );
    }
}

pub fn common_get_error() -> String {
    if DISTRO.name.to_uppercase() == "Ubuntu".to_uppercase() {
        if DISTRO.version_id < "21".to_owned() {
            return "".to_owned();
        }
    } else {
        // to-do: check other distros
    }
    return "".to_owned();
}
