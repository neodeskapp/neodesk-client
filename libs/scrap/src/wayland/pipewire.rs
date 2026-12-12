use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::os::unix::io::AsRawFd;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tracing::{debug, error, trace, warn};

use dbus::{
    arg::{OwnedFd, PropMap, RefArg, Variant},
    blocking::{Proxy, SyncConnection},
    message::{MatchRule, MessageType},
};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app::AppSink;

use lazy_static::lazy_static;
use serde::{Deserialize, Serialize};

use hbb_common::{bail, config, serde_json, ResultType};

use super::capturable::PixelProvider;
use super::capturable::{Capturable, Recorder};
use super::display::{clear_wayland_displays_cache, get_displays, Displays};
use super::remote_desktop_portal::OrgFreedesktopPortalRemoteDesktop as remote_desktop_portal;
use super::request_portal::{OrgFreedesktopPortalRequest, OrgFreedesktopPortalRequestResponse};
use super::screencast_portal::OrgFreedesktopPortalScreenCast as screencast_portal;

lazy_static! {
    pub static ref RDP_SESSION_INFO: Mutex<Option<RdpSessionInfo>> = Mutex::new(None);
}

#[derive(Serialize, Deserialize)]
// For KDE Plasma only, because GNOME provides position info.
struct PipewireDisplayOffsetCache {
    // We need to compare the displays, because:
    // 1. On Archlinux KDE Plasma
    // 2. One display, and connect, remember share choice.
    // 3. Plug in another monitor.
    // 4. The portal will reuse the restore token, no new share choice dialog, but the share screen is different.
    //    The controlling side will see the new monitor.
    // All displays as one string for easy comparison
    // name1-x1-y1-width1-height1;name2-x2-y2-width2-height2;...
    display_key: String,
    restore_token: String,
    offsets: HashMap<String, (i32, i32)>,
}

static USE_SCREENCAST_PORTAL: AtomicBool = AtomicBool::new(false);

/// The installed host uses uinput. A standalone host gets input through the
/// RemoteDesktop portal instead.
pub fn set_use_screencast_portal(enabled: bool) {
    USE_SCREENCAST_PORTAL.store(enabled, Ordering::SeqCst);
}

pub(crate) fn is_server_running() -> bool {
    USE_SCREENCAST_PORTAL.load(Ordering::SeqCst)
}

impl PipewireDisplayOffsetCache {
    fn displays_to_key(displays: &Arc<Displays>) -> String {
        displays
            .displays
            .iter()
            .map(|d| format!("{}-{}-{}-{}-{}", d.name, d.x, d.y, d.width, d.height))
            .collect::<Vec<String>>()
            .join(";")
    }
}

#[inline]
pub fn close_session_and_clear_token() -> ResultType<()> {
    let result = close_selected_session();
    config::LocalConfig::set_option(RESTORE_TOKEN_CONF_KEY.to_owned(), String::new());
    write_offset_cache(None);
    result
}

fn close_selected_session() -> ResultType<()> {
    let result = RDP_SESSION_INFO
        .lock()
        .unwrap()
        .take()
        .map(|session| session.close());
    clear_wayland_displays_cache();
    result.transpose()?;
    Ok(())
}

pub fn cancel_pending_session() {
    if let Err(error) = close_selected_session() {
        debug!("The cancelled portal session could not be closed: {error}");
    }
}

#[inline]
pub fn is_rdp_session_hold() -> bool {
    matches!(RDP_SESSION_INFO.try_lock(), Ok(info) if info.is_some())
}

pub fn try_close_session(should_close: impl FnOnce() -> bool) -> bool {
    let mut rdp_info = RDP_SESSION_INFO.lock().unwrap();
    let mut close = false;
    if let Some(rdp_info) = &*rdp_info {
        // If is server running and restore token is supported, there's no need to keep the session.
        if is_server_running() && rdp_info.is_support_restore_token && should_close() {
            close = true;
        }
    }
    if close {
        if let Some(session) = rdp_info.take() {
            if let Err(error) = session.close() {
                debug!("The idle portal session could not be closed: {error}");
            }
        }
        clear_wayland_displays_cache();
    }
    close
}

pub struct RdpSessionInfo {
    pub conn: Arc<SyncConnection>,
    pub streams: Vec<PwStreamInfo>,
    pub fd: OwnedFd,
    pub session: dbus::Path<'static>,
    pub is_support_restore_token: bool,
    pub resolution: Arc<Mutex<Option<(usize, usize)>>>,
    restore: PortalRestoreTokens,
    positions_checked: bool,
    offset_cache: Option<PipewireDisplayOffsetCache>,
}

struct PortalRestoreTokens {
    requested: String,
    returned: String,
}

impl PortalRestoreTokens {
    fn from_start(
        requested: String,
        started: &OrgFreedesktopPortalRequestResponse,
        supported: bool,
    ) -> Self {
        let returned = if supported {
            started
                .results
                .get(RESTORE_TOKEN)
                .and_then(|token| token.as_str())
                .unwrap_or_default()
                .to_owned()
        } else {
            String::new()
        };
        Self {
            requested,
            returned,
        }
    }
}

impl RdpSessionInfo {
    fn close(&self) -> Result<(), dbus::Error> {
        let session = self.conn.with_proxy(
            "org.freedesktop.portal.Desktop",
            self.session.clone(),
            Duration::from_secs(1),
        );
        session.method_call("org.freedesktop.portal.Session", "Close", ())
    }
}

pub fn save_approved_selection() {
    if let Some(info) = RDP_SESSION_INFO.lock().unwrap().as_mut() {
        if !info.is_support_restore_token {
            return;
        }
        config::LocalConfig::set_option(
            RESTORE_TOKEN_CONF_KEY.to_owned(),
            info.restore.returned.clone(),
        );
        if info.positions_checked {
            write_offset_cache(info.offset_cache.as_ref());
        }
    }
}
#[derive(Debug, Clone)]
pub struct PwStreamInfo {
    pub path: u64,
    id: Option<String>,
    source_type: u64,
    position: (i32, i32),
    position_known: bool,
    size: (usize, usize),
}

impl PwStreamInfo {
    pub fn get_size(&self) -> (usize, usize) {
        self.size
    }

    pub fn get_position(&self) -> (i32, i32) {
        self.position
    }
}

#[derive(Debug)]
pub struct DBusError(String);

impl std::fmt::Display for DBusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(s) = self;
        write!(f, "{}", s)
    }
}

impl Error for DBusError {}

#[derive(Debug)]
pub struct GStreamerError(String);

impl std::fmt::Display for GStreamerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self(s) = self;
        write!(f, "{}", s)
    }
}

impl Error for GStreamerError {}

#[derive(Clone)]
pub struct PipeWireCapturable {
    // connection needs to be kept alive for recording
    dbus_conn: Arc<SyncConnection>,
    fd: OwnedFd,
    path: u64,
    source_type: u64,
    pub primary: bool,
    pub position: (i32, i32),
    pub logical_size: (usize, usize),
    pub physical_size: (usize, usize),
}

impl PipeWireCapturable {
    fn new(
        conn: Arc<SyncConnection>,
        fd: OwnedFd,
        resolution: Arc<Mutex<Option<(usize, usize)>>>,
        stream: &PwStreamInfo,
    ) -> Self {
        // alternative to get screen resolution as stream.size is not always correct ex: on fractional scaling
        // https://github.com/rustdesk/rustdesk/issues/6116#issuecomment-1817724244
        let physical_size = get_res(Self {
            dbus_conn: conn.clone(),
            fd: fd.clone(),
            path: stream.path,
            source_type: stream.source_type,
            primary: false,
            position: stream.position,
            logical_size: stream.size,
            physical_size: (0, 0),
        })
        .unwrap_or(stream.size);
        *resolution.lock().unwrap() = Some(physical_size);
        Self {
            dbus_conn: conn,
            fd,
            path: stream.path,
            source_type: stream.source_type,
            primary: false,
            position: stream.position,
            logical_size: stream.size,
            physical_size,
        }
    }
}

impl std::fmt::Debug for PipeWireCapturable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PipeWireCapturable {{dbus: {}, fd: {}, path: {}, source_type: {}}}",
            self.dbus_conn.unique_name(),
            self.fd.as_raw_fd(),
            self.path,
            self.source_type
        )
    }
}

impl Capturable for PipeWireCapturable {
    fn name(&self) -> String {
        let type_str = match self.source_type {
            1 => "Desktop",
            2 => "Window",
            _ => "Unknow",
        };
        format!("Pipewire {}, path: {}", type_str, self.path)
    }

    fn geometry_relative(&self) -> Result<(f64, f64, f64, f64), Box<dyn Error>> {
        Ok((0.0, 0.0, 1.0, 1.0))
    }

    fn before_input(&mut self) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn recorder(&self, _capture_cursor: bool) -> Result<Box<dyn Recorder>, Box<dyn Error>> {
        Ok(Box::new(PipeWireRecorder::new(self.clone())?))
    }
}

fn get_res(capturable: PipeWireCapturable) -> Result<(usize, usize), Box<dyn Error>> {
    let mut rec = PipeWireRecorder::new(capturable)?;
    if let Some(sample) = rec.pull_sample(300)? {
        let cap = sample
            .get_caps()
            .ok_or("Failed get caps")?
            .get_structure(0)
            .ok_or("Failed to get structure")?;
        let w: i32 = cap.get_value("width")?.get_some()?;
        let h: i32 = cap.get_value("height")?.get_some()?;
        let w = w as usize;
        let h = h as usize;
        Ok((w, h))
    } else {
        Err(Box::new(GStreamerError(
            "Error getting screen resolution".into(),
        )))
    }
}

pub struct PipeWireRecorder {
    buffer: Option<gst::MappedBuffer<gst::buffer::Readable>>,
    buffer_cropped: Vec<u8>,
    pix_fmt: String,
    is_cropped: bool,
    pipeline: gst::Pipeline,
    appsink: AppSink,
    width: usize,
    height: usize,
    saved_raw_data: Vec<u8>, // for faster compare and copy
    dmabuf_frame: Vec<u8>,
    dmabuf_fallback: Option<PipeWireCapturable>,
    terminal_error: Option<String>,
}

// A DRM format without a modifier suffix denotes linear memory. Restrict capture to
// packed 32-bit formats that can be copied directly for the encoder.
const DMABUF_CAPS: &str = "video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format={XR24,XB24}";

impl PipeWireRecorder {
    pub fn new(capturable: PipeWireCapturable) -> ResultType<Self> {
        let pipeline = gst::Pipeline::new(None);

        let src = gst::ElementFactory::make("pipewiresrc", None)?;
        src.set_property("fd", &capturable.fd.as_raw_fd())?;
        src.set_property("path", &format!("{}", capturable.path))?;
        src.set_property("keepalive_time", &1_000.as_raw_fd())?;

        // For some reason pipewire blocks on destruction of AppSink if this is not set to true,
        // see: https://gitlab.freedesktop.org/pipewire/pipewire/-/issues/982
        src.set_property("always-copy", &true)?;

        // COSMIC/Wayland fix: insert videoconvert between pipewiresrc and appsink.
        // xdg-desktop-portal-cosmic's modifier negotiation fails when the downstream
        // format set is too narrow (appsink only accepts BGRx/RGBx), producing
        // "no more output formats" / not-negotiated (-4). videoconvert accepts any
        // system-memory video/x-raw format, widening negotiation so the portal can
        // settle on a format it can deliver via its SHM path.
        let convert = gst::ElementFactory::make("videoconvert", None)?;

        let sink = gst::ElementFactory::make("appsink", None)?;
        sink.set_property("drop", &true)?;
        sink.set_property("max-buffers", &1u32)?;

        pipeline.add_many(&[&src, &convert, &sink])?;
        src.link(&convert)?;
        convert.link(&sink)?;

        let appsink = sink
            .dynamic_cast::<AppSink>()
            .map_err(|_| GStreamerError("Sink element is expected to be an appsink!".into()))?;
        let mut caps = gst::Caps::new_empty();
        caps.merge_structure(gst::structure::Structure::new(
            "video/x-raw",
            &[("format", &"BGRx")],
        ));
        caps.merge_structure(gst::structure::Structure::new(
            "video/x-raw",
            &[("format", &"RGBx")],
        ));
        appsink.set_caps(Some(&caps));

        let (pipeline, appsink, system_memory) =
            start_capture_pipeline(pipeline, appsink, || build_dmabuf_pipeline(&capturable))?;
        Ok(Self::from_running_pipeline(
            pipeline,
            appsink,
            system_memory.then_some(capturable),
        ))
    }

    fn from_running_pipeline(
        pipeline: gst::Pipeline,
        appsink: AppSink,
        dmabuf_fallback: Option<PipeWireCapturable>,
    ) -> Self {
        Self {
            pipeline,
            appsink,
            buffer: None,
            pix_fmt: "".into(),
            width: 0,
            height: 0,
            buffer_cropped: vec![],
            is_cropped: false,
            saved_raw_data: Vec::new(),
            dmabuf_frame: Vec::new(),
            dmabuf_fallback,
            terminal_error: None,
        }
    }
}

fn start_capture_pipeline(
    pipeline: gst::Pipeline,
    appsink: AppSink,
    dmabuf: impl FnOnce() -> ResultType<(gst::Pipeline, AppSink)>,
) -> ResultType<(gst::Pipeline, AppSink, bool)> {
    match play_pipeline(&pipeline, &appsink) {
        Ok(()) => Ok((pipeline, appsink, true)),
        Err(error) => {
            warn!(
                "[gstreamer] System-memory capture failed ({error}), retrying with linear DMA-BUF"
            );
            stop_pipeline(&pipeline);
            let (pipeline, appsink) = dmabuf().map_err(|retry| {
                GStreamerError(format!("{error}; DMA-BUF retry failed: {retry}"))
            })?;
            Ok((pipeline, appsink, false))
        }
    }
}

fn play_pipeline(pipeline: &gst::Pipeline, appsink: &AppSink) -> ResultType<()> {
    pipeline.set_state(gst::State::Playing)?;
    let (result, state, pending) = pipeline.get_state(gst::ClockTime::from_mseconds(2000));
    if is_server_running() {
        // Wait before opening another stream to avoid a PipeWire race.
        std::thread::sleep(Duration::from_millis(150));
    }
    check_pipeline_error(pipeline)?;
    result?;
    let negotiated = appsink
        .get_static_pad("sink")
        .and_then(|pad| pad.get_current_caps())
        .and_then(|caps| {
            let video = caps.get_structure(0)?;
            Some(
                video.get::<i32>("width").ok().flatten()? > 0
                    && video.get::<i32>("height").ok().flatten()? > 0,
            )
        })
        .unwrap_or(false);
    if state != gst::State::Playing || !negotiated {
        bail!("Capture pipeline did not negotiate: state={state:?}, pending={pending:?}");
    }
    Ok(())
}

fn check_pipeline_error(pipeline: &gst::Pipeline) -> ResultType<()> {
    if let Some(bus) = pipeline.get_bus() {
        if let Some(message) = bus.pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos]) {
            match message.view() {
                gst::MessageView::Error(error) => {
                    bail!(
                        "GStreamer capture failed: {} ({:?})",
                        error.get_error(),
                        error.get_debug()
                    );
                }
                gst::MessageView::Eos(..) => bail!("The capture stream ended"),
                _ => {}
            }
        }
    }
    Ok(())
}

fn stop_pipeline(pipeline: &gst::Pipeline) {
    if let Err(e) = pipeline.set_state(gst::State::Null) {
        warn!("[gstreamer] Failed to stop pipeline: {}", e);
    }
    let _ = pipeline.get_state(gst::ClockTime::from_mseconds(2000));
}

// Same as the pipeline in `PipeWireRecorder::new`, but for DMA-BUF: no videoconvert (it cannot
// import DMA-BUF) and no always-copy (it copies only the PipeWire chunk, whose size is a
// placeholder for DMA-BUF, 1 byte on niri; the frame is read through the fd instead).
fn build_dmabuf_pipeline(capturable: &PipeWireCapturable) -> ResultType<(gst::Pipeline, AppSink)> {
    let pipeline = gst::Pipeline::new(None);
    // Clock waits on stale capture timestamps can exhaust the compositor's buffers.
    pipeline.use_clock(None::<&gst::Clock>);

    let src = gst::ElementFactory::make("pipewiresrc", None)?;
    src.set_property("fd", &capturable.fd.as_raw_fd())?;
    src.set_property("path", &format!("{}", capturable.path))?;
    src.set_property("keepalive_time", &1_000.as_raw_fd())?;

    let sink = gst::ElementFactory::make("appsink", None)?;
    sink.set_property("drop", &true)?;
    sink.set_property("max-buffers", &1u32)?;

    pipeline.add_many(&[&src, &sink])?;
    src.link(&sink)?;

    let appsink = sink
        .dynamic_cast::<AppSink>()
        .map_err(|_| GStreamerError("Sink element is expected to be an appsink!".into()))?;
    let caps = DMABUF_CAPS
        .parse::<gst::Caps>()
        .map_err(|_| GStreamerError("Invalid DMA-BUF caps".into()))?;
    appsink.set_caps(Some(&caps));

    if let Err(e) = play_pipeline(&pipeline, &appsink) {
        stop_pipeline(&pipeline);
        return Err(e.into());
    }
    Ok((pipeline, appsink))
}

// libgstallocators is part of gst-plugins-base, which pipewiresrc and gstreamer-video need anyway.
#[link(name = "gstallocators-1.0")]
extern "C" {
    fn gst_is_dmabuf_memory(mem: *mut std::ffi::c_void) -> std::os::raw::c_int;
    fn gst_dmabuf_memory_get_fd(mem: *mut std::ffi::c_void) -> std::os::raw::c_int;
}

/// Copy a linear BGRx/RGBx DMA-BUF frame into `out` as packed rows of `w * 4` bytes.
/// A normal map of such a buffer covers only the PipeWire chunk size, so read through the fd.
/// Returns `Ok(false)`, with `out` unchanged, for a frame that does not fit its dmabuf.
fn read_linear_dmabuf(
    buf: &gst::Buffer,
    w: usize,
    h: usize,
    out: &mut Vec<u8>,
) -> Result<bool, Box<dyn Error>> {
    use hbb_common::libc;
    #[repr(C)]
    struct DmaBufSync {
        flags: u64,
    }
    // _IOW('b', 0, struct dma_buf_sync)
    const DMA_BUF_IOCTL_SYNC: u64 = 0x4008_6200;
    const DMA_BUF_SYNC_READ: u64 = 1;
    const DMA_BUF_SYNC_END: u64 = 4;

    if buf.n_memory() != 1 {
        return Err(GStreamerError(format!("DMA-BUF with {} memories", buf.n_memory())).into());
    }
    let mem = buf.peek_memory(0);
    let mem_ptr = unsafe { mem.as_ptr() } as *mut std::ffi::c_void;
    if unsafe { gst_is_dmabuf_memory(mem_ptr) } == 0 {
        return Err(GStreamerError("Buffer memory is not DMA-BUF".into()).into());
    }
    let fd = unsafe { gst_dmabuf_memory_get_fd(mem_ptr) };
    if fd < 0 {
        return Err(GStreamerError("DMA-BUF memory has no fd".into()).into());
    }
    let Some(row_len) = w.checked_mul(4) else {
        return Ok(false);
    };
    let (stride, plane_offset) = match buf.get_meta::<gstreamer_video::VideoMeta>() {
        Some(m) => match m.get_stride().first().zip(m.get_offset().first()) {
            Some((&stride, &offset)) if stride > 0 => (stride as usize, offset),
            _ => return Ok(false),
        },
        None => (row_len, 0),
    };
    let Some(start) = mem.get_offset().checked_add(plane_offset) else {
        return Ok(false);
    };
    // Map only what the dmabuf holds, so a bad stride or offset is an error, not a SIGBUS.
    let size = unsafe { libc::lseek(fd, 0, libc::SEEK_END) };
    if size < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if size == 0 || size as u64 > isize::MAX as u64 {
        return Ok(false);
    }
    let len = size as usize;
    let map = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    if map == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error().into());
    }
    // Sync makes the CPU view coherent with the GPU around the read.
    // The kernel asks callers to restart it on EINTR / EAGAIN.
    let sync = |flags: u64| -> Result<(), Box<dyn Error>> {
        let mut arg = DmaBufSync { flags };
        loop {
            if unsafe { libc::ioctl(fd, DMA_BUF_IOCTL_SYNC as _, &mut arg) } == 0 {
                return Ok(());
            }
            let err = std::io::Error::last_os_error();
            if !matches!(err.raw_os_error(), Some(libc::EINTR) | Some(libc::EAGAIN)) {
                return Err(err.into());
            }
        }
    };
    let copied = sync(DMA_BUF_SYNC_READ).and_then(|_| {
        let src = unsafe { std::slice::from_raw_parts(map as *const u8, len) };
        let packed = pack_rows(src, start, stride, row_len, h, out);
        if !packed {
            // Caps can carry a new size while the buffer is still from the old allocation,
            // like the system-memory size mismatch (pipewire#985): drop the frame.
            trace!(
                "DMA-BUF frame of {}x{} at offset {} and stride {} does not fit {} bytes, dropping it!",
                w,
                h,
                start,
                stride,
                len
            );
        }
        sync(DMA_BUF_SYNC_READ | DMA_BUF_SYNC_END).map(|_| packed)
    });
    if unsafe { libc::munmap(map, len) } != 0 {
        let err = std::io::Error::last_os_error();
        // Runs once per frame, so a persistent failure must not write a line per frame.
        hbb_common::throttled_log!(
            Duration::from_secs(60),
            warn,
            "[gstreamer] Failed to unmap DMA-BUF frame: {}",
            err
        );
    }
    copied
}

/// Copy `h` rows of `row_len` bytes that start `stride` bytes apart at `start` into `out`.
/// Returns false, with `out` unchanged, when the rows do not fit in `src`.
fn pack_rows(
    src: &[u8],
    start: usize,
    stride: usize,
    row_len: usize,
    h: usize,
    out: &mut Vec<u8>,
) -> bool {
    // Checked: stride and offset come from the compositor, and a wrapped sum would pass the guard.
    let end = stride
        .checked_mul(h.saturating_sub(1))
        .and_then(|n| n.checked_add(start))
        .and_then(|n| n.checked_add(row_len));
    if h == 0 || row_len == 0 || stride < row_len || end.map_or(true, |end| end > src.len()) {
        return false;
    }
    out.clear();
    out.reserve(row_len * h);
    for y in 0..h {
        let row = start + y * stride;
        out.extend_from_slice(&src[row..row + row_len]);
    }
    true
}

/// Whether a `VideoCropMeta` rectangle `(x, y, width, height)` lies inside a `w` x `h` frame.
fn crop_fits((x, y, crop_w, crop_h): (u32, u32, u32, u32), w: usize, h: usize) -> bool {
    crop_w > 0
        && crop_h > 0
        && x.checked_add(crop_w).map_or(false, |r| r as usize <= w)
        && y.checked_add(crop_h).map_or(false, |b| b as usize <= h)
}

/// GStreamer pixel format for a DRM fourcc name with the same byte order.
fn drm_format_pix_fmt(drm_format: Option<&str>) -> Option<&'static str> {
    match drm_format {
        Some("XR24") => Some("BGRx"),
        Some("XB24") => Some("RGBx"),
        _ => None,
    }
}

fn is_dmabuf_sample(sample: &gst::Sample) -> bool {
    sample
        .get_caps()
        .and_then(|caps| caps.get_features(0))
        .map_or(false, |f| f.contains("memory:DMABuf"))
}

impl PipeWireRecorder {
    // Same steps as `capture` for system memory, with the frame read through the dmabuf fd.
    fn capture_dmabuf(&mut self, sample: gst::Sample) -> Result<PixelProvider<'_>, Box<dyn Error>> {
        let cap = sample
            .get_caps()
            .ok_or("Failed get caps")?
            .get_structure(0)
            .ok_or("Failed to get structure")?;
        let w: i32 = cap.get_value("width")?.get_some()?;
        let h: i32 = cap.get_value("height")?.get_some()?;
        if w <= 0 || h <= 0 {
            return Ok(PixelProvider::NONE);
        }
        let w = w as usize;
        let h = h as usize;
        let drm_format = cap.get::<&str>("drm-format")?;
        let pix_fmt = drm_format_pix_fmt(drm_format).ok_or_else(|| {
            GStreamerError(format!("Unsupported DMA-BUF format {:?}", drm_format))
        })?;

        let buf = sample
            .get_buffer_owned()
            .ok_or_else(|| GStreamerError("Failed to get owned buffer.".into()))?;
        let mut crop = buf
            .get_meta::<gstreamer_video::VideoCropMeta>()
            .map(|m| m.get_rect());
        // only crop if necessary
        if Some((0, 0, w as u32, h as u32)) == crop {
            crop = None;
        }
        // The compositor sets the crop; one left from an old allocation must not slice past the frame.
        if let Some(c) = crop.filter(|&c| !crop_fits(c, w, h)) {
            trace!(
                "DMA-BUF crop {:?} does not fit {}x{}, dropping it!",
                c,
                w,
                h
            );
            return Ok(PixelProvider::NONE);
        }
        if !read_linear_dmabuf(&buf, w, h, &mut self.dmabuf_frame)? {
            return Ok(PixelProvider::NONE);
        }
        if let Err(..) = crate::would_block_if_equal(&mut self.saved_raw_data, &self.dmabuf_frame) {
            return Ok(PixelProvider::NONE);
        }
        let (width, height, data) = if let Some((x_off, y_off, w_crop, h_crop)) = crop {
            let x_off = x_off as usize;
            let y_off = y_off as usize;
            let w_crop = w_crop as usize;
            let h_crop = h_crop as usize;
            self.buffer_cropped.clear();
            // BGRx is 4 bytes per pixel
            self.buffer_cropped.reserve(w_crop * h_crop * 4);
            for y in y_off..(y_off + h_crop) {
                let i = 4 * (w * y + x_off);
                self.buffer_cropped
                    .extend(&self.dmabuf_frame[i..i + 4 * w_crop]);
            }
            (w_crop, h_crop, self.buffer_cropped.as_slice())
        } else {
            (w, h, self.dmabuf_frame.as_slice())
        };
        match pix_fmt {
            "BGRx" => Ok(PixelProvider::BGR0(width, height, data)),
            "RGBx" => Ok(PixelProvider::RGB0(width, height, data)),
            _ => Err(Box::new(GStreamerError(format!(
                "Unreachable! Unknown pix_fmt, {}",
                pix_fmt
            )))),
        }
    }
}

impl PipeWireRecorder {
    fn pull_sample(&mut self, timeout_ms: u64) -> Result<Option<gst::Sample>, Box<dyn Error>> {
        if let Some(error) = &self.terminal_error {
            return Err(GStreamerError(error.clone()).into());
        }
        match self.pull_sample_with_fallback(timeout_ms) {
            Ok(sample) => Ok(sample),
            Err(error) => {
                let error = error.to_string();
                self.terminal_error = Some(error.clone());
                Err(GStreamerError(error).into())
            }
        }
    }

    fn pull_sample_with_fallback(&mut self, timeout_ms: u64) -> ResultType<Option<gst::Sample>> {
        let timeout = gst::ClockTime::from_mseconds(timeout_ms);
        let sample = self.appsink.try_pull_sample(timeout);
        let Err(error) = check_pipeline_error(&self.pipeline) else {
            return Ok(sample);
        };
        let Some(capturable) = self.dmabuf_fallback.take() else {
            return Err(error);
        };
        warn!("[gstreamer] {error}, retrying with linear DMA-BUF");
        stop_pipeline(&self.pipeline);
        (self.pipeline, self.appsink) = build_dmabuf_pipeline(&capturable)
            .map_err(|retry| GStreamerError(format!("{error}; DMA-BUF retry failed: {retry}")))?;
        let sample = self.appsink.try_pull_sample(timeout);
        check_pipeline_error(&self.pipeline)?;
        Ok(sample)
    }
}

impl Recorder for PipeWireRecorder {
    fn capture(&mut self, timeout_ms: u64) -> Result<PixelProvider<'_>, Box<dyn Error>> {
        if let Some(sample) = self.pull_sample(timeout_ms)? {
            if is_dmabuf_sample(&sample) {
                return self.capture_dmabuf(sample);
            }
            let cap = sample
                .get_caps()
                .ok_or("Failed get caps")?
                .get_structure(0)
                .ok_or("Failed to get structure")?;
            let w: i32 = cap.get_value("width")?.get_some()?;
            let h: i32 = cap.get_value("height")?.get_some()?;
            if w <= 0 || h <= 0 {
                return Ok(PixelProvider::NONE);
            }
            let w = w as usize;
            let h = h as usize;
            self.pix_fmt = cap
                .get::<&str>("format")?
                .ok_or("Failed to get pixel format")?
                .to_string();

            let buf = sample
                .get_buffer_owned()
                .ok_or_else(|| GStreamerError("Failed to get owned buffer.".into()))?;
            let mut crop = buf
                .get_meta::<gstreamer_video::VideoCropMeta>()
                .map(|m| m.get_rect());
            // only crop if necessary
            if Some((0, 0, w as u32, h as u32)) == crop {
                crop = None;
            }
            let buf = buf
                .into_mapped_buffer_readable()
                .map_err(|_| GStreamerError("Failed to map buffer.".into()))?;
            if let Err(..) = crate::would_block_if_equal(&mut self.saved_raw_data, buf.as_slice()) {
                return Ok(PixelProvider::NONE);
            }
            let buf_size = buf.get_size();
            // BGRx is 4 bytes per pixel
            if buf_size != (w * h * 4) {
                // for some reason the width and height of the caps do not guarantee correct buffer
                // size, so ignore those buffers, see:
                // https://gitlab.freedesktop.org/pipewire/pipewire/-/issues/985
                trace!(
                    "Size of mapped buffer: {} does NOT match size of capturable {}x{}@BGRx, \
                    dropping it!",
                    buf_size,
                    w,
                    h
                );
            } else {
                // Copy region specified by crop into self.buffer_cropped
                // TODO: Figure out if ffmpeg provides a zero copy alternative
                if let Some((x_off, y_off, w_crop, h_crop)) = crop {
                    if !crop_fits((x_off, y_off, w_crop, h_crop), w, h) {
                        return Ok(PixelProvider::NONE);
                    }
                    let x_off = x_off as usize;
                    let y_off = y_off as usize;
                    let w_crop = w_crop as usize;
                    let h_crop = h_crop as usize;
                    self.buffer_cropped.clear();
                    let data = buf.as_slice();
                    // BGRx is 4 bytes per pixel
                    self.buffer_cropped.reserve(w_crop * h_crop * 4);
                    for y in y_off..(y_off + h_crop) {
                        let i = 4 * (w * y + x_off);
                        self.buffer_cropped.extend(&data[i..i + 4 * w_crop]);
                    }
                    self.width = w_crop;
                    self.height = h_crop;
                } else {
                    self.width = w;
                    self.height = h;
                }
                self.is_cropped = crop.is_some();
                self.buffer = Some(buf);
            }
        } else {
            return Ok(PixelProvider::NONE);
        }
        if self.buffer.is_none() {
            return Err(Box::new(GStreamerError("No buffer available!".into())));
        }
        let buf = if self.is_cropped {
            self.buffer_cropped.as_slice()
        } else {
            self.buffer
                .as_ref()
                .ok_or("Failed to get buffer as ref")?
                .as_slice()
        };
        match self.pix_fmt.as_str() {
            "BGRx" => Ok(PixelProvider::BGR0(self.width, self.height, buf)),
            "RGBx" => Ok(PixelProvider::RGB0(self.width, self.height, buf)),
            _ => Err(Box::new(GStreamerError(format!(
                "Unreachable! Unknown pix_fmt, {}",
                &self.pix_fmt
            )))),
        }
    }
}

impl Drop for PipeWireRecorder {
    fn drop(&mut self) {
        if let Err(err) = self.pipeline.set_state(gst::State::Null) {
            warn!("Failed to stop GStreamer pipeline: {}.", err);
        }
        // Wait for state change to complete to avoid races during PipeWire teardown.
        let _ = self.pipeline.get_state(gst::ClockTime::from_mseconds(2000));
    }
}

// The request object path a portal method call will use, derived from our unique
// bus name and the `handle_token` we pass in the call arguments. Knowing it up
// front lets us subscribe to the `Response` signal *before* making the call.
// https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html
fn get_request_path(
    conn: &SyncConnection,
    handle_token: &str,
) -> Result<dbus::Path<'static>, dbus::Error> {
    let sender = conn.unique_name().trim_start_matches(':').replace('.', "_");
    dbus::Path::new(format!(
        "/org/freedesktop/portal/desktop/request/{}/{}",
        sender, handle_token
    ))
    .map_err(|_| dbus::Error::new_failed("Failed to construct portal request path"))
}

pub fn get_portal(conn: &SyncConnection) -> Proxy<&SyncConnection> {
    conn.with_proxy(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        Duration::from_millis(1000),
    )
}

fn streams_from_response(response: OrgFreedesktopPortalRequestResponse) -> Vec<PwStreamInfo> {
    (move || {
        Some(
            response
                .results
                .get("streams")?
                .as_iter()?
                .next()?
                .as_iter()?
                .filter_map(|stream| {
                    let mut itr = stream.as_iter()?;
                    let path = itr.next()?.as_u64()?;
                    let (keys, values): (Vec<(usize, &dyn RefArg)>, Vec<(usize, &dyn RefArg)>) =
                        itr.next()?
                            .as_iter()?
                            .enumerate()
                            .partition(|(i, _)| i % 2 == 0);
                    let attributes = keys
                        .iter()
                        .filter_map(|(_, key)| Some(key.as_str()?.to_owned()))
                        .zip(
                            values
                                .iter()
                                .map(|(_, arg)| *arg)
                                .collect::<Vec<&dyn RefArg>>(),
                        )
                        .collect::<HashMap<String, &dyn RefArg>>();
                    let mut info = PwStreamInfo {
                        path,
                        id: attributes
                            .get("id")
                            .and_then(|value| value.as_str())
                            .filter(|id| !id.is_empty())
                            .map(str::to_owned),
                        source_type: attributes
                            .get("source_type")
                            .map_or(Some(0), |v| v.as_u64())?,
                        position: (0, 0),
                        position_known: false,
                        size: (0, 0),
                    };
                    let v = attributes
                        .get("size")?
                        .as_iter()?
                        .filter_map(|v| {
                            Some(
                                v.as_iter()?
                                    .map(|x| x.as_i64().unwrap_or(0))
                                    .collect::<Vec<i64>>(),
                            )
                        })
                        .next();
                    if let Some(v) = v {
                        if v.len() == 2 {
                            info.size.0 = v[0] as _;
                            info.size.1 = v[1] as _;
                        }
                    }
                    if let Some(pos) = attributes.get("position") {
                        let v = pos
                            .as_iter()?
                            .filter_map(|v| {
                                Some(
                                    v.as_iter()?
                                        .map(|x| x.as_i64().unwrap_or(0))
                                        .collect::<Vec<i64>>(),
                                )
                            })
                            .next();
                        if let Some(v) = v {
                            if v.len() == 2 {
                                info.position.0 = v[0] as _;
                                info.position.1 = v[1] as _;
                                info.position_known = true;
                            }
                        }
                    }
                    Some(info)
                })
                .collect::<Vec<PwStreamInfo>>(),
        )
    })()
    .unwrap_or_default()
}

const RESTORE_TOKEN: &str = "restore_token";
const RESTORE_TOKEN_CONF_KEY: &str = "wayland-restore-token";
const PIPEWIRE_DISPLAY_OFFSET_CONF_KEY: &str = "wayland-pipewire-display-offset";

pub fn has_restore_token() -> bool {
    !config::LocalConfig::get_option(RESTORE_TOKEN_CONF_KEY).is_empty()
}

pub fn get_available_cursor_modes() -> Result<u32, dbus::Error> {
    let conn = SyncConnection::new_session()?;
    let portal = get_portal(&conn);
    portal.available_cursor_modes()
}

fn wait_for_portal_response(
    cancelled: &AtomicBool,
    deadline: Instant,
    mut take_response: impl FnMut() -> Option<OrgFreedesktopPortalRequestResponse>,
    mut process: impl FnMut(Duration) -> ResultType<()>,
    close: impl FnOnce(),
) -> ResultType<OrgFreedesktopPortalRequestResponse> {
    let response = (|| loop {
        if cancelled.load(Ordering::Acquire) {
            bail!("The screen selection request was cancelled");
        }
        if let Some(response) = take_response() {
            match response.response {
                0 => return Ok(response),
                1 => bail!("The screen selection was cancelled"),
                code => bail!("The desktop portal refused screen capture (response {code})"),
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            bail!("Timed out waiting for the screen selection");
        }
        process(remaining.min(Duration::from_millis(100)))?;
    })();
    if response.is_err() {
        close();
    }
    response
}

fn portal_request(
    conn: &SyncConnection,
    cancelled: &AtomicBool,
    deadline: Instant,
    handle_token: &str,
    mut args: PropMap,
    submit: impl FnOnce(PropMap) -> Result<dbus::Path<'static>, dbus::Error>,
) -> ResultType<OrgFreedesktopPortalRequestResponse> {
    if cancelled.load(Ordering::Acquire) {
        bail!("The screen selection request was cancelled");
    }

    // Match before calling the method. A portal can respond immediately.
    let path = get_request_path(conn, handle_token)?;
    let mut rule = MatchRule::new();
    rule.path = Some(path.clone());
    rule.msg_type = Some(MessageType::Signal);
    rule.sender = Some("org.freedesktop.portal.Desktop".into());
    rule.interface = Some("org.freedesktop.portal.Request".into());
    rule.member = Some("Response".into());

    let response = Arc::new(Mutex::new(None));
    let received = response.clone();
    let subscription =
        conn.add_match(rule, move |r: OrgFreedesktopPortalRequestResponse, _, _| {
            *received.lock().unwrap() = Some(r);
            true
        })?;
    args.insert(
        "handle_token".into(),
        Variant(Box::new(handle_token.to_owned())),
    );
    let request = submit(args);
    let result = match request {
        Ok(request) => wait_for_portal_response(
            cancelled,
            deadline,
            || response.lock().unwrap().take(),
            |duration| Ok(conn.process(duration).map(|_| ())?),
            || {
                let request = conn.with_proxy(
                    "org.freedesktop.portal.Desktop",
                    request,
                    Duration::from_secs(1),
                );
                let _ = request.close();
            },
        ),
        Err(error) => Err(error.into()),
    };
    let _ = conn.remove_match(subscription);
    result
}

fn request_remote_desktop(
    capture_cursor: bool,
    cancelled: &AtomicBool,
    token: Option<&str>,
) -> ResultType<RdpSessionInfo> {
    gst::init()?;
    let conn = Arc::new(SyncConnection::new_session()?);
    let portal = get_portal(&conn);
    let screencast = is_server_running();
    let supports_restore = screencast && screencast_portal::version(&portal).is_ok_and(|v| v >= 4);
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut args: PropMap = HashMap::new();
    args.insert(
        "session_handle_token".into(),
        Variant(Box::new("u1".to_owned())),
    );
    let created = portal_request(&conn, cancelled, deadline, "u1", args, |args| {
        if screencast {
            screencast_portal::create_session(&portal, args)
        } else {
            remote_desktop_portal::create_session(&portal, args)
        }
    })?;
    let session = created
        .results
        .get("session_handle")
        .and_then(|value| value.as_str())
        .ok_or_else(|| DBusError("The desktop portal did not return a session handle".into()))?;
    let session = dbus::Path::new(session.to_owned()).map_err(DBusError)?;

    if !screencast {
        let mut args: PropMap = HashMap::new();
        args.insert("types".into(), Variant(Box::new(7u32)));
        portal_request(&conn, cancelled, deadline, "u2", args, |args| {
            portal.select_devices(session.clone(), args)
        })?;
    }
    let mut args: PropMap = HashMap::new();
    args.insert("types".into(), Variant(Box::new(1u32)));
    if screencast {
        args.insert("multiple".into(), Variant(Box::new(true)));
        if capture_cursor
            && portal
                .available_cursor_modes()
                .is_ok_and(|modes| modes & 0x2 != 0)
        {
            args.insert("cursor_mode".into(), Variant(Box::new(2u32)));
        }
    }
    let requested = if supports_restore {
        args.insert("persist_mode".into(), Variant(Box::new(2u32)));
        let requested = token
            .map(str::to_owned)
            .unwrap_or_else(|| config::LocalConfig::get_option(RESTORE_TOKEN_CONF_KEY));
        if !requested.is_empty() {
            args.insert(RESTORE_TOKEN.into(), Variant(Box::new(requested.clone())));
        }
        requested
    } else {
        String::new()
    };
    portal_request(&conn, cancelled, deadline, "u3", args, |args| {
        portal.select_sources(session.clone(), args)
    })?;
    let started = portal_request(&conn, cancelled, deadline, "u4", HashMap::new(), |args| {
        if screencast {
            screencast_portal::start(&portal, session.clone(), "", args)
        } else {
            remote_desktop_portal::start(&portal, session.clone(), "", args)
        }
    })?;
    let restore = PortalRestoreTokens::from_start(requested, &started, supports_restore);
    let streams = streams_from_response(started);
    if streams.is_empty() {
        bail!("The desktop portal did not return any screen streams");
    }
    let fd = portal.open_pipe_wire_remote(session.clone(), HashMap::new())?;
    if cancelled.load(Ordering::Acquire) {
        bail!("The screen selection request was cancelled");
    }
    Ok(RdpSessionInfo {
        conn,
        streams,
        fd,
        session,
        is_support_restore_token: supports_restore,
        resolution: Arc::new(Mutex::new(None)),
        restore,
        positions_checked: false,
        offset_cache: None,
    })
}

pub fn get_capturables(cancelled: &AtomicBool) -> Result<Vec<PipeWireCapturable>, Box<dyn Error>> {
    let mut rdp_connection = match RDP_SESSION_INFO.lock() {
        Ok(conn) => conn,
        Err(err) => return Err(Box::new(err)),
    };

    if rdp_connection.is_none() {
        *rdp_connection = Some(request_remote_desktop(false, cancelled, None)?);
    }

    let rdp_info = match rdp_connection.as_mut() {
        Some(res) => res,
        None => {
            return Err(Box::new(DBusError("RDP response is None.".into())));
        }
    };

    rdp_info
        .streams
        .iter()
        .map(|s| -> Result<_, Box<dyn Error>> {
            if cancelled.load(Ordering::Acquire) {
                return Err(DBusError("The screen selection request was cancelled".into()).into());
            }
            Ok(PipeWireCapturable::new(
                rdp_info.conn.clone(),
                rdp_info.fd.clone(),
                rdp_info.resolution.clone(),
                s,
            ))
        })
        .collect()
}

// The logical size reported by portal may be different from the size reported by `get_displays()`.
// So we need to use the workaround here.
// 1. openSUSE, KDE Plasma
// 2. Kubuntu 24.04 TLS, after running `sudo apt install plasma-workspace-wayland`
// Maybe it's a bug, and we can remove this workaround in the future.
pub fn try_fix_logical_size(shared_displays: &mut Vec<crate::Display>) {
    if !is_server_running() {
        return;
    }

    let wayland_displays = get_displays();
    if wayland_displays.displays.is_empty() {
        return;
    }

    for sd in shared_displays.iter_mut() {
        if let crate::Display::WAYLAND(d) = sd {
            let capturable = &mut d.0;
            for wd in wayland_displays.displays.iter() {
                if capturable.position.0 == wd.x && capturable.position.1 == wd.y {
                    if let Some(logical_size) = wd.logical_size {
                        if capturable.physical_size.0 != wd.width as usize
                            || capturable.physical_size.1 != wd.height as usize
                        {
                            // If "Full Workspace" is selected in the portal dialog,
                            // the physical size reported by portal may not match the display info.
                            debug!(
                            "Physical size of capturable ({:?}) does not match display info: ({:?}) - ({:?}). Skipping logical size fix.",
                            capturable.position,
                            capturable.physical_size,
                            (wd.width as usize, wd.height as usize)
                        );
                            break;
                        }

                        if capturable.logical_size.0 != logical_size.0 as usize
                            || capturable.logical_size.1 != logical_size.1 as usize
                        {
                            warn!(
                            "Fixing logical size of capturable from {:?} to {:?} based on display info {:?}.",
                            capturable.logical_size,
                            logical_size,
                            wd
                        );
                            capturable.logical_size =
                                (logical_size.0 as usize, logical_size.1 as usize);
                        }
                    }
                    break;
                }
            }
        }
    }
}

pub fn fill_displays(
    mouse_move_to: impl Fn(i32, i32),
    get_cursor_pos: fn() -> Option<(i32, i32)>,
    shared_displays: &mut Vec<crate::Display>,
    cancelled: &AtomicBool,
) -> ResultType<()> {
    if !is_server_running() {
        return Ok(());
    }

    let mut rdp_connection = RDP_SESSION_INFO.lock().unwrap();
    let Some(rdp_info) = rdp_connection.as_mut() else {
        bail!("RDP session info is None when filling display positions.");
    };
    let all_displays = get_displays();
    if !rdp_info.positions_checked {
        if all_displays.displays.len() > 1 {
            try_fill_positions(
                mouse_move_to,
                get_cursor_pos,
                &all_displays,
                shared_displays,
                rdp_info,
                cancelled,
            )?;
        }
        if cancelled.load(Ordering::Acquire) {
            bail!("The screen selection request was cancelled");
        }
        rdp_info.positions_checked = true;
    }

    if all_displays.displays.len() > 1 {
        sort_streams(&all_displays, shared_displays, &mut rdp_info.streams);
    }

    if let Some(crate::Display::WAYLAND(display)) = shared_displays.first_mut() {
        display.0.primary = true;
    }

    Ok(())
}

fn try_fill_positions(
    mouse_move_to: impl Fn(i32, i32),
    get_cursor_pos: fn() -> Option<(i32, i32)>,
    displays: &Arc<Displays>,
    shared_displays: &mut Vec<crate::Display>,
    selection: &mut RdpSessionInfo,
    cancelled: &AtomicBool,
) -> ResultType<()> {
    if selection.streams.iter().all(|stream| stream.position_known) {
        return Ok(());
    }
    let display_key = PipewireDisplayOffsetCache::displays_to_key(displays);
    let offset_cache = config::LocalConfig::get_option(PIPEWIRE_DISPLAY_OFFSET_CONF_KEY);
    if let Ok(cache) = serde_json::from_str::<PipewireDisplayOffsetCache>(&offset_cache) {
        if let Some(cache) = reuse_stream_offsets(
            cache,
            &display_key,
            &selection.restore,
            &mut selection.streams,
        ) {
            for (display, stream) in shared_displays.iter_mut().zip(&selection.streams) {
                if let crate::Display::WAYLAND(display) = display {
                    display.0.position = stream.position;
                }
            }
            selection.offset_cache = Some(cache);
            return Ok(());
        }
    }

    let mut ambiguous = Vec::new();
    for (index, display) in shared_displays.iter_mut().enumerate() {
        let (crate::Display::WAYLAND(display), Some(stream)) =
            (display, selection.streams.get_mut(index))
        else {
            continue;
        };
        if stream.position_known {
            continue;
        }
        let mut matches = displays.displays.iter().filter(|output| {
            display.0.physical_size == (output.width as usize, output.height as usize)
        });
        if let Some(output) = matches.next() {
            if matches.next().is_some() {
                ambiguous.push(index);
            } else {
                stream.position = (output.x, output.y);
                stream.position_known = true;
                display.0.position = stream.position;
            }
        }
    }

    if !ambiguous.is_empty() && get_available_cursor_modes().is_ok_and(|modes| modes & 0x2 != 0) {
        fill_multi_matched_positions_cursor(
            mouse_move_to,
            get_cursor_pos,
            displays,
            shared_displays,
            selection,
            ambiguous,
            cancelled,
        )?;
    }

    if cancelled.load(Ordering::Acquire) {
        bail!("The screen selection request was cancelled");
    }
    selection.offset_cache =
        make_offset_cache(display_key, &selection.restore.returned, &selection.streams);
    Ok(())
}

fn reuse_stream_offsets(
    mut cache: PipewireDisplayOffsetCache,
    display_key: &str,
    restore: &PortalRestoreTokens,
    streams: &mut [PwStreamInfo],
) -> Option<PipewireDisplayOffsetCache> {
    if restore.requested.is_empty()
        || cache.restore_token != restore.requested
        || cache.display_key != display_key
    {
        return None;
    }
    if !restore_stream_offsets(&cache.offsets, streams) {
        return None;
    }
    cache.restore_token = restore.returned.clone();
    Some(cache)
}

fn restore_stream_offsets(
    offsets: &HashMap<String, (i32, i32)>,
    streams: &mut [PwStreamInfo],
) -> bool {
    if offsets.len() != streams.len() {
        return false;
    }
    let mut matched = HashSet::new();
    let positions = streams
        .iter()
        .map(|stream| {
            let id = stream.id.as_deref()?;
            if !matched.insert(id) {
                return None;
            }
            offsets.get(id).copied()
        })
        .collect::<Option<Vec<_>>>();
    let Some(positions) = positions else {
        return false;
    };
    for (stream, position) in streams.iter_mut().zip(positions) {
        stream.position = position;
        stream.position_known = true;
    }
    true
}

fn make_offset_cache(
    display_key: String,
    returned_token: &str,
    streams: &[PwStreamInfo],
) -> Option<PipewireDisplayOffsetCache> {
    if returned_token.is_empty() || streams.iter().any(|stream| !stream.position_known) {
        return None;
    }
    let offsets = streams
        .iter()
        .filter_map(|stream| Some((stream.id.clone()?, stream.position)))
        .collect::<HashMap<_, _>>();
    (offsets.len() == streams.len()).then(|| PipewireDisplayOffsetCache {
        display_key,
        restore_token: returned_token.to_owned(),
        offsets,
    })
}

fn write_offset_cache(cache: Option<&PipewireDisplayOffsetCache>) {
    let serialized = cache
        .filter(|cache| !cache.restore_token.is_empty())
        .and_then(|cache| serde_json::to_string(&cache).ok())
        .unwrap_or_default();
    config::LocalConfig::set_option(PIPEWIRE_DISPLAY_OFFSET_CONF_KEY.to_owned(), serialized);
}

fn compare_left_up_corner(w: usize, d1: &[u8], d2: &[u8]) -> bool {
    if w == 0 {
        return false;
    }
    if d1.len() != d2.len() {
        return false;
    }
    let bpp = 4; // BGR0/RGB0
    let stride = w.saturating_mul(bpp);
    if stride == 0 || d1.len() < stride || d2.len() < stride {
        return false;
    }
    let h = d1.len() / stride;
    if h == 0 {
        return false;
    }

    let roi_w = std::cmp::min(36, w);
    let roi_h = std::cmp::min(36, h);
    let mut diff_px = 0usize;
    let total_px = roi_w * roi_h;
    // Minimum number of differing pixels required to consider images different.
    const MIN_DIFF_PIXELS: usize = 8;
    // Divisor for threshold calculation: allows up to 1/8 of ROI pixels to differ before returning true.
    const DIFF_THRESHOLD_DIVISOR: usize = 8;
    let threshold = std::cmp::max(MIN_DIFF_PIXELS, total_px / DIFF_THRESHOLD_DIVISOR);

    for y in 0..roi_h {
        let row_off = y * stride;
        for x in 0..roi_w {
            let i = row_off + x * bpp;
            let a = &d1[i..i + bpp];
            let b = &d2[i..i + bpp];
            if a != b {
                diff_px += 1;
                if diff_px >= threshold {
                    return true;
                }
            }
        }
    }
    false
}

fn mouse_move_to_(
    mouse_move_to: &impl Fn(i32, i32),
    get_cursor_pos: fn() -> Option<(i32, i32)>,
    x: i32,
    y: i32,
) {
    const MOVE_MOUSE_TIMEOUT: Duration = Duration::from_millis(150);
    let start = std::time::Instant::now();
    while start.elapsed() < MOVE_MOUSE_TIMEOUT {
        mouse_move_to(x, y);
        std::thread::sleep(Duration::from_millis(20));
        if let Some((x1, y1)) = get_cursor_pos() {
            if x1 == x && y1 == y {
                return;
            }
        }
    }
    warn!(
        "Failed to move mouse to ({}, {}) within timeout: {:?}.",
        x, y, &MOVE_MOUSE_TIMEOUT
    );
}

fn matching_cursor_streams<'a>(
    selected: &[PwStreamInfo],
    cursor_streams: &'a [PwStreamInfo],
) -> Vec<Option<&'a PwStreamInfo>> {
    selected
        .iter()
        .map(|stream| {
            let id = stream.id.as_deref()?;
            if selected
                .iter()
                .filter(|other| other.id.as_deref() == Some(id))
                .count()
                != 1
            {
                return None;
            }
            let mut matching = cursor_streams
                .iter()
                .filter(|other| other.id.as_deref() == Some(id));
            let cursor = matching.next()?;
            (matching.next().is_none()
                && cursor.size == stream.size
                && cursor.source_type == stream.source_type)
                .then_some(cursor)
        })
        .collect()
}

fn probe_cursor_offsets(
    selected: &mut [PwStreamInfo],
    cursor_streams: &[PwStreamInfo],
    ambiguous: &[usize],
    mut locate: impl FnMut(usize, &PwStreamInfo) -> ResultType<Option<(i32, i32)>>,
) -> ResultType<bool> {
    let matching = matching_cursor_streams(selected, cursor_streams);
    let same_selection =
        matching.len() == cursor_streams.len() && matching.iter().all(Option::is_some);
    for &index in ambiguous {
        if let Some(cursor) = matching.get(index).copied().flatten() {
            if let Some(position) = locate(index, cursor)? {
                selected[index].position = position;
                selected[index].position_known = true;
            }
        }
    }
    Ok(same_selection)
}

fn fill_multi_matched_positions_cursor(
    mouse_move_to: impl Fn(i32, i32),
    get_cursor_pos: fn() -> Option<(i32, i32)>,
    displays: &Arc<Displays>,
    shared_displays: &mut Vec<crate::Display>,
    selection: &mut RdpSessionInfo,
    ambiguous: Vec<usize>,
    cancelled: &AtomicBool,
) -> ResultType<()> {
    if selection.restore.returned.is_empty()
        || !ambiguous
            .iter()
            .any(|&index| selection.streams[index].id.is_some())
    {
        return Ok(());
    }
    let cursor = match request_remote_desktop(true, cancelled, Some(&selection.restore.returned)) {
        Ok(cursor) => cursor,
        Err(error) if !cancelled.load(Ordering::Acquire) => {
            warn!("Could not verify the positions of matching portal streams: {error}");
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let mut matched: HashSet<_> = selection
        .streams
        .iter()
        .filter(|stream| stream.position_known)
        .map(|stream| stream.position)
        .collect();
    let same_selection = probe_cursor_offsets(
        &mut selection.streams,
        &cursor.streams,
        &ambiguous,
        |index, stream| {
            if cancelled.load(Ordering::Acquire) {
                bail!("The screen selection request was cancelled");
            }
            let Some(crate::Display::WAYLAND(display)) = shared_displays.get(index) else {
                return Ok(None);
            };
            let candidates: Vec<_> = displays
                .displays
                .iter()
                .filter(|output| {
                    !matched.contains(&(output.x, output.y))
                        && display.0.physical_size
                            == (output.width as usize, output.height as usize)
                })
                .map(|output| (output.x, output.y))
                .collect();
            let position = match candidates.as_slice() {
                [] => None,
                [position] => Some(*position),
                _ => find_cursor_position(
                    &mouse_move_to,
                    get_cursor_pos,
                    &cursor,
                    stream,
                    &candidates,
                )?,
            };
            if let Some(position) = position {
                matched.insert(position);
            }
            Ok(position)
        },
    )?;
    // The cursor probe can rotate the restore token again when it restores
    // the same selection. A different selection must never replace our token.
    if same_selection && !cursor.restore.returned.is_empty() {
        selection.restore.returned = cursor.restore.returned;
    }
    for (display, stream) in shared_displays.iter_mut().zip(&selection.streams) {
        if let crate::Display::WAYLAND(display) = display {
            display.0.position = stream.position;
        }
    }
    Ok(())
}

fn find_cursor_position(
    mouse_move_to: &impl Fn(i32, i32),
    get_cursor_pos: fn() -> Option<(i32, i32)>,
    cursor: &RdpSessionInfo,
    stream: &PwStreamInfo,
    candidates: &[(i32, i32)],
) -> ResultType<Option<(i32, i32)>> {
    const CAPTURE_TIMEOUT_MS: u64 = 1_000;
    // Keep the cursor out of the corner used as the reference frame.
    mouse_move_to_(mouse_move_to, get_cursor_pos, 300, 300);
    let mut recorder = PipeWireRecorder::new(PipeWireCapturable {
        dbus_conn: cursor.conn.clone(),
        fd: cursor.fd.clone(),
        path: stream.path,
        source_type: stream.source_type,
        primary: false,
        position: stream.position,
        logical_size: stream.size,
        physical_size: (0, 0),
    })?;
    let (bgr, width, reference) = match recorder.capture(CAPTURE_TIMEOUT_MS) {
        Ok(PixelProvider::BGR0(width, _, frame)) => (true, width, frame.to_vec()),
        Ok(PixelProvider::RGB0(width, _, frame)) => (false, width, frame.to_vec()),
        _ => return Ok(None),
    };
    for &(x, y) in candidates {
        mouse_move_to_(mouse_move_to, get_cursor_pos, x + 8, y + 8);
        recorder.saved_raw_data.clear();
        let data = match recorder.capture(CAPTURE_TIMEOUT_MS) {
            Ok(PixelProvider::BGR0(_, _, data)) if bgr => data,
            Ok(PixelProvider::RGB0(_, _, data)) if !bgr => data,
            _ => continue,
        };
        if compare_left_up_corner(width, &reference, data) {
            return Ok(Some((x, y)));
        }
    }
    Ok(None)
}

fn sort_streams<T>(
    displays: &Displays,
    shared_displays: &mut Vec<T>,
    streams: &mut Vec<PwStreamInfo>,
) {
    if streams.len() != shared_displays.len() {
        error!("Cannot sort PipeWire streams without their paired displays");
        return;
    }

    let order = displays.displays.get(displays.primary).into_iter().chain(
        displays
            .displays
            .iter()
            .enumerate()
            .filter_map(|(i, display)| (i != displays.primary).then_some(display)),
    );
    let mut paired = streams
        .drain(..)
        .zip(shared_displays.drain(..))
        .collect::<Vec<_>>();
    let mut sorted = Vec::with_capacity(paired.len());
    for display in order {
        let at_origin = |stream: &PwStreamInfo| stream.position == (display.x, display.y);
        let matches_size = |stream: &PwStreamInfo| {
            stream.size == (display.width as usize, display.height as usize)
                || display
                    .logical_size
                    .is_some_and(|(width, height)| stream.size == (width as usize, height as usize))
        };
        let matching_monitor = paired
            .iter()
            .enumerate()
            .filter(|(_, (stream, _))| at_origin(stream) && matches!(stream.source_type, 0 | 1))
            .min_by_key(|(_, (stream, _))| (!matches_size(stream), stream.source_type != 1))
            .map(|(index, _)| index);
        if let Some(index) = matching_monitor {
            sorted.push(paired.remove(index));
        }
    }
    // A window or workspace may share a monitor's origin. The PipeWire node ID
    // identifies a duplicate within this session.
    let mut seen = HashSet::new();
    sorted.extend(paired);
    for (stream, display) in sorted {
        if seen.insert(stream.path) {
            streams.push(stream);
            shared_displays.push(display);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hbb_common::platform::linux::WaylandDisplayInfo;

    fn stream(path: u64, id: &str, position: (i32, i32), source_type: u64) -> PwStreamInfo {
        PwStreamInfo {
            path,
            id: Some(id.to_owned()),
            position,
            source_type,
            position_known: false,
            size: (1920, 1080),
        }
    }

    #[test]
    fn mixed_layout_keeps_a_workspace_sharing_a_monitor_origin() {
        let monitor = |name: &str, x| WaylandDisplayInfo {
            name: name.into(),
            x,
            y: 0,
            width: 1920,
            height: 1080,
            logical_size: None,
            refresh_rate: 60,
            transform: 0,
        };
        let displays = Displays {
            primary: 1,
            displays: vec![monitor("left", 0), monitor("right", 1920)],
        };
        // KDE reports Full Workspace as Monitor. Put it ahead of the actual
        // primary stream at the same origin and give it the combined width.
        let workspace = PwStreamInfo {
            size: (3840, 1080),
            ..stream(10, "workspace", (1920, 0), 1)
        };
        let mut streams = vec![
            workspace.clone(),
            stream(11, "left", (0, 0), 1),
            stream(12, "right", (1920, 0), 1),
            workspace,
        ];
        let mut paired = vec!["workspace", "left", "right", "duplicate"];
        sort_streams(&displays, &mut paired, &mut streams);
        assert_eq!(paired, ["right", "left", "workspace"]);
        assert_eq!(
            streams.iter().map(|stream| stream.path).collect::<Vec<_>>(),
            [12, 11, 10]
        );
    }

    #[test]
    fn restoration_reads_the_request_token_and_rekeys_offsets_to_the_returned_token() {
        let offsets = HashMap::from([("left".into(), (0, 0)), ("right".into(), (1920, 0))]);
        let cache = PipewireDisplayOffsetCache {
            display_key: "two monitors".to_owned(),
            restore_token: "request".to_owned(),
            offsets,
        };
        let mut streams = [
            stream(20, "right", (0, 0), 1),
            stream(21, "left", (0, 0), 1),
        ];
        let mut results: PropMap = HashMap::new();
        results.insert(
            RESTORE_TOKEN.into(),
            Variant(Box::new("returned".to_owned())),
        );
        let started = OrgFreedesktopPortalRequestResponse {
            response: 0,
            results,
        };
        let restore = PortalRestoreTokens::from_start("request".to_owned(), &started, true);
        let cache = reuse_stream_offsets(cache, "two monitors", &restore, &mut streams).unwrap();
        assert_eq!(cache.restore_token, "returned");
        assert_eq!(streams[0].position, (1920, 0));
        assert_eq!(streams[1].position, (0, 0));

        streams[0].id = streams[1].id.clone();
        assert!(reuse_stream_offsets(
            cache,
            "two monitors",
            &PortalRestoreTokens {
                requested: "returned".into(),
                returned: "new".into()
            },
            &mut streams
        )
        .is_none());
        assert_eq!(streams[0].position, (1920, 0));
    }

    #[test]
    fn cursor_probe_uses_the_second_portal_sessions_stream_identity() {
        let mut selected = [
            stream(10, "left", (0, 0), 1),
            stream(11, "right", (0, 0), 1),
        ];
        let mut temporary = [
            stream(40, "right", (0, 0), 1),
            stream(41, "left", (0, 0), 1),
        ];
        let locate =
            |_, stream: &PwStreamInfo| Ok(Some((if stream.path == 41 { 0 } else { 1920 }, 0)));
        assert!(probe_cursor_offsets(&mut selected, &temporary, &[0, 1], locate).unwrap());
        assert_eq!(selected[0].position, (0, 0));
        assert_eq!(selected[1].position, (1920, 0));

        temporary[0].id = temporary[1].id.clone();
        assert!(
            !probe_cursor_offsets(&mut selected, &temporary, &[0, 1], |_, _| {
                panic!("a duplicate identity must remain ambiguous")
            })
            .unwrap()
        );
    }

    #[test]
    fn ambiguous_stream_geometry_is_not_cached() {
        let streams = [stream(20, "right", (0, 0), 1)];
        assert!(make_offset_cache("one monitor".into(), "returned", &streams).is_none());
    }

    #[test]
    fn portal_wait_respects_cancellation_even_when_a_late_approval_arrives() {
        let closes = std::cell::Cell::new(0);
        let close = || closes.set(closes.get() + 1);
        let cancelled = AtomicBool::new(false);
        let mut ready = None;
        let ok = OrgFreedesktopPortalRequestResponse {
            response: 0,
            results: HashMap::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        let result = wait_for_portal_response(
            &cancelled,
            deadline,
            || ready.take(),
            |_| {
                cancelled.store(true, Ordering::Release);
                Ok(())
            },
            close,
        );
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert_eq!(closes.get(), 1);
        ready = Some(ok);
        let result = wait_for_portal_response(
            &cancelled,
            deadline,
            || ready.take(),
            |_| panic!("already cancelled"),
            close,
        );
        assert!(result.is_err());
        assert!(ready.is_some());
        cancelled.store(false, Ordering::Release);
        assert!(wait_for_portal_response(
            &cancelled,
            deadline,
            || ready.take(),
            |_| panic!("already approved"),
            close,
        )
        .is_ok());
        assert_eq!(closes.get(), 2);
        ready = Some(OrgFreedesktopPortalRequestResponse {
            response: 1,
            results: HashMap::new(),
        });
        assert!(wait_for_portal_response(
            &cancelled,
            deadline,
            || ready.take(),
            |_| panic!("already refused"),
            close,
        )
        .is_err());
        assert_eq!(closes.get(), 3);
    }

    fn test_pipeline(source: &str) -> (gst::Pipeline, AppSink) {
        gst::init().unwrap();
        let pipeline = gst::parse_launch(&format!(
            "{source} ! video/x-raw,format=BGRx,width=16,height=16 ! appsink name=capture"
        ))
        .unwrap()
        .dynamic_cast::<gst::Pipeline>()
        .unwrap();
        let sink = pipeline
            .get_by_name("capture")
            .unwrap()
            .dynamic_cast::<AppSink>()
            .unwrap();
        (pipeline, sink)
    }

    #[test]
    fn an_unnegotiated_pipeline_is_replaced_before_the_recorder_opens() {
        let (pipeline, sink) = test_pipeline("appsrc");
        let (pipeline, sink, system_memory) = start_capture_pipeline(pipeline, sink, || {
            let (pipeline, sink) = test_pipeline("videotestsrc is-live=true");
            play_pipeline(&pipeline, &sink)?;
            Ok((pipeline, sink))
        })
        .unwrap();
        assert!(!system_memory);
        let mut recorder = PipeWireRecorder::from_running_pipeline(pipeline, sink, None);
        assert!(matches!(
            recorder.capture(100),
            Ok(PixelProvider::BGR0(16, 16, _))
        ));
    }

    #[test]
    fn a_recorder_keeps_reporting_end_of_stream_after_the_bus_message_is_consumed() {
        let (pipeline, sink) = test_pipeline("videotestsrc is-live=true");
        play_pipeline(&pipeline, &sink).unwrap();
        pipeline
            .get_bus()
            .unwrap()
            .post(&gst::message::Eos::new())
            .unwrap();
        let mut recorder = PipeWireRecorder::from_running_pipeline(pipeline, sink, None);
        let first = recorder.pull_sample(100).unwrap_err().to_string();
        assert!(first.contains("stream ended"));
        assert_eq!(recorder.pull_sample(100).unwrap_err().to_string(), first);
    }

    #[test]
    fn pipeline_checks_for_errors_after_the_initial_state_wait() {
        gst::init().unwrap();
        let pipeline = gst::Pipeline::new(None);
        pipeline.set_state(gst::State::Playing).unwrap();
        let _ = pipeline.get_state(gst::ClockTime::from_mseconds(100));
        assert!(check_pipeline_error(&pipeline).is_ok());
        let error = gst::message::Error::new(gst::CoreError::Negotiation, "no common format");
        pipeline.get_bus().unwrap().post(&error).unwrap();
        let error = check_pipeline_error(&pipeline).unwrap_err();
        assert!(error.to_string().contains("no common format"));
        stop_pipeline(&pipeline);
    }

    #[test]
    fn rejects_empty_crop_rectangles() {
        assert!(!crop_fits((0, 0, 20, 0), 20, 20));
        assert!(!crop_fits((0, 0, 0, 20), 20, 20));
        assert!(crop_fits((0, 0, 20, 20), 20, 20));
    }

    #[test]
    fn token_lookup_returns_while_portal_slot_is_held() {
        let pending_picker = RDP_SESSION_INFO.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let lookup = std::thread::spawn(move || {
            let _ = tx.send(is_rdp_session_hold());
        });
        let result = rx.recv_timeout(Duration::from_secs(1));
        drop(pending_picker);
        lookup.join().unwrap();
        assert_eq!(result, Ok(false));
    }

    #[test]
    fn a_strided_dmabuf_frame_comes_out_as_packed_rows() {
        // 2x2 BGRx frame at offset 3 with stride 12: 4 bytes of padding after each row.
        let mut src = vec![0xEE; 3 + 12 * 2];
        src[3..11].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        src[15..23].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        let mut out = Vec::new();
        assert!(pack_rows(&src, 3, 12, 8, 2, &mut out));
        assert_eq!(out, (1..=16).collect::<Vec<u8>>());
    }

    #[test]
    fn a_dmabuf_too_small_for_its_stride_is_dropped() {
        let mut out = Vec::new();
        assert!(pack_rows(&[1; 20], 0, 12, 8, 2, &mut out));
        let frame = out.clone();
        assert!(!pack_rows(&[2; 19], 0, 12, 8, 2, &mut out));
        // A dropped frame leaves the last good one in place.
        assert_eq!(out, frame);
    }

    #[test]
    fn niri_drm_formats_map_to_encoder_pixel_formats() {
        assert_eq!(drm_format_pix_fmt(Some("XR24")), Some("BGRx"));
        assert_eq!(drm_format_pix_fmt(Some("XB24")), Some("RGBx"));
        assert_eq!(drm_format_pix_fmt(Some("NV12")), None);
    }
}
