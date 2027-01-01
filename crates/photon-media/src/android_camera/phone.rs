//! The NDK calls.
//!
//! Every handle is made, used and closed on the capture thread. The device's callbacks are
//! given a number rather than a pointer, so one that comes late has nothing freed to touch.

#![allow(unsafe_code)]

use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::mem::MaybeUninit;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use ndk_sys as ffi;
use ndk_sys::camera_status_t as Status;
use photon_platform::{BoxFuture, CameraError, CaptureEnd, CaptureHandle, VideoFrameSink};
use photon_text::tr;
use photon_types::{I420Frame, MediaDevice, MediaDeviceKind};

use super::{Facing, chosen_size, packed_plane, turn, yuv_sizes};
use crate::captured_frame::CapturedFrame;
use crate::device_enumeration::{PUMP_LOOK, PumpEnd, pump, stop_thread};
use crate::upright::turned;

// `ndk-sys` declares these calls and links nothing for them.
#[link(name = "camera2ndk")]
unsafe extern "C" {}

const ID_PREFIX: &str = "camera2:";
/// Latest-picture reading needs two; one more for the camera to fill meanwhile.
const IMAGES: i32 = 3;
/// `ACAMERA_TYPE_BYTE` and `ACAMERA_TYPE_INT32`.
const BYTES: u8 = 0;
const INTS: u8 = 1;

/// The phone's own cameras. The caller sees to the camera permission.
#[derive(Debug, Clone, Copy, Default)]
pub struct AndroidCameraBackend;

impl photon_platform::CameraBackend for AndroidCameraBackend {
    fn capabilities(&self) -> photon_platform::CameraCaps {
        photon_platform::CameraCaps { available: true }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        Box::pin(async { Ok(devices(&cameras(&manager()?)?)) })
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        Box::pin(async move { start(device_id, sink) })
    }
}

fn start(device_id: Option<String>, sink: VideoFrameSink) -> Result<CaptureHandle, CameraError> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let end = CaptureEnd::default();
    let ended = end.clone();
    let (opened, opening) = mpsc::sync_channel(1);
    let thread = std::thread::Builder::new()
        .name("camera".to_owned())
        .spawn(move || capture(device_id, &sink, &stopping, &ended, &opened))
        .map_err(|error| failed(format!("no camera thread: {error}")))?;
    match opening.recv() {
        Ok(Ok(())) => Ok(CaptureHandle::new(move || stop_thread(&stop, thread)).with_end(end)),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(failed("the camera thread ended while opening".to_owned())),
    }
}

/// The capture thread: open, deliver pictures until told to stop or the camera goes, close.
fn capture(
    device_id: Option<String>,
    sink: &VideoFrameSink,
    stop: &AtomicBool,
    end: &CaptureEnd,
    opened: &SyncSender<Result<(), CameraError>>,
) {
    let open = match Open::new(device_id) {
        Ok(open) => open,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    if opened.send(Ok(())).is_err() {
        return;
    }
    let mut unreadable: u64 = 0;
    let ran = pump(
        stop,
        || {
            open.arrived.recv_timeout(PUMP_LOOK).ok()?;
            let AcquireResult::Image(image) = open.reader.acquire_latest_image().ok()? else {
                return None;
            };
            let picture = i420(&image);
            if picture.is_none() {
                unreadable = unreadable.saturating_add(1);
                if unreadable == 1 {
                    tracing::warn!("a camera picture could not be read");
                }
            }
            picture
        },
        || open.lost.is_lost(),
        // Held upright is assumed: nothing here can ask how the screen is turned.
        |picture| {
            let picture = turned(picture, turn(open.sensor, open.facing, 0));
            (**sink)(CapturedFrame::Planar(picture).into_picture());
        },
    );
    if ran == PumpEnd::Failed {
        tracing::error!("the camera was taken away");
        end.signal();
    }
}

fn i420(image: &Image) -> Option<I420Frame> {
    let width = usize::try_from(image.width().ok()?).ok()?;
    let height = usize::try_from(image.height().ok()?).ok()?;
    let plane = |index: i32, width: usize, height: usize| {
        packed_plane(
            image.plane_data(index).ok()?,
            usize::try_from(image.plane_row_stride(index).ok()?).ok()?,
            usize::try_from(image.plane_pixel_stride(index).ok()?).ok()?,
            width,
            height,
        )
    };
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    I420Frame::from_planes(
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        &plane(0, width, height)?,
        &plane(1, half_width, half_height)?,
        &plane(2, half_width, half_height)?,
        0,
    )
}

/// A handle from the NDK, given back when dropped.
struct Owned<T> {
    handle: NonNull<T>,
    free: unsafe extern "C" fn(*mut T),
}

impl<T> Owned<T> {
    /// # Safety
    /// `handle` is null or a handle nothing else frees, and `free` is what frees it.
    unsafe fn new(
        handle: *mut T,
        free: unsafe extern "C" fn(*mut T),
        doing: &str,
    ) -> Result<Self, CameraError> {
        let handle = NonNull::new(handle).ok_or_else(|| failed(format!("{doing}: no handle")))?;
        Ok(Self { handle, free })
    }

    const fn get(&self) -> *mut T {
        self.handle.as_ptr()
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: by `new`, the handle is live until this, its only release.
        unsafe { (self.free)(self.handle.as_ptr()) }
    }
}

/// A handle made by a call that writes it to where it is pointed.
///
/// # Safety
/// When `make` answers OK it has written either null or a handle that `free` frees.
unsafe fn made<T>(
    doing: &str,
    device_id: &str,
    free: unsafe extern "C" fn(*mut T),
    make: impl FnOnce(*mut *mut T) -> Status,
) -> Result<Owned<T>, CameraError> {
    let mut handle = ptr::null_mut();
    check(make(&raw mut handle), doing, device_id)?;
    // SAFETY: the caller's promise, and null when nothing was written.
    unsafe { Owned::new(handle, free, doing) }
}

unsafe extern "C" fn close_device(device: *mut ffi::ACameraDevice) {
    // SAFETY: `Owned` passes the open device, once.
    let status = unsafe { ffi::ACameraDevice_close(device) };
    if status != Status::ACAMERA_OK {
        tracing::warn!(status = status.0, "the camera did not close cleanly");
    }
}

fn check(status: Status, doing: &str, device_id: &str) -> Result<(), CameraError> {
    let device_id = || device_id.to_owned();
    match status {
        Status::ACAMERA_OK => Ok(()),
        Status::ACAMERA_ERROR_PERMISSION_DENIED => Err(CameraError::PermissionDenied),
        Status::ACAMERA_ERROR_CAMERA_IN_USE | Status::ACAMERA_ERROR_MAX_CAMERA_IN_USE => {
            Err(CameraError::Busy {
                device_id: device_id(),
            })
        }
        other => Err(failed(format!("{doing}: camera status {}", other.0))),
    }
}

fn failed(what: String) -> CameraError {
    CameraError::Backend {
        source: what.into(),
    }
}

fn manager() -> Result<Owned<ffi::ACameraManager>, CameraError> {
    // SAFETY: a new manager, or null, and `delete` is what frees it.
    unsafe {
        Owned::new(
            ffi::ACameraManager_create(),
            ffi::ACameraManager_delete,
            "making the camera manager",
        )
    }
}

struct Camera {
    id: CString,
    facing: Facing,
    sensor: i32,
    sizes: Vec<(u32, u32)>,
}

/// The cameras that can send YUV, the front ones first.
fn cameras(manager: &Owned<ffi::ACameraManager>) -> Result<Vec<Camera>, CameraError> {
    // SAFETY: the manager is live, and the list written is freed by `deleteCameraIdList`.
    let list = unsafe {
        made(
            "listing cameras",
            "",
            ffi::ACameraManager_deleteCameraIdList,
            |out| ffi::ACameraManager_getCameraIdList(manager.get(), out),
        )
    }?;
    // SAFETY: the list is live, and holds `numCameras` strings.
    let ids: Vec<CString> = unsafe {
        let list = &*list.get();
        (0..usize::try_from(list.numCameras).unwrap_or(0))
            .map(|at| CStr::from_ptr(*list.cameraIds.add(at)).to_owned())
            .collect()
    };
    let mut cameras = Vec::new();
    for id in ids {
        match camera(manager, id) {
            Ok(camera) if !camera.sizes.is_empty() => cameras.push(camera),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "a camera could not be asked about"),
        }
    }
    cameras.sort_by_key(|camera| camera.facing);
    Ok(cameras)
}

fn camera(manager: &Owned<ffi::ACameraManager>, id: CString) -> Result<Camera, CameraError> {
    // SAFETY: manager and id are live, and `ACameraMetadata_free` frees what is written.
    let about = unsafe {
        made("reading a camera", "", ffi::ACameraMetadata_free, |out| {
            ffi::ACameraManager_getCameraCharacteristics(manager.get(), id.as_ptr(), out)
        })
    }?;
    let facing = entry(
        &about,
        ffi::acamera_metadata_tag::ACAMERA_LENS_FACING,
        BYTES,
    )
    .and_then(|entry| {
        // SAFETY: a byte entry holds `count` bytes while `about` lives.
        unsafe { values(entry.data.u8_, entry.count) }
            .first()
            .copied()
    });
    let sensor = entry(
        &about,
        ffi::acamera_metadata_tag::ACAMERA_SENSOR_ORIENTATION,
        INTS,
    )
    .and_then(|entry| {
        // SAFETY: an int32 entry holds `count` numbers while `about` lives.
        unsafe { values(entry.data.i32_, entry.count) }
            .first()
            .copied()
    });
    let sizes = entry(
        &about,
        ffi::acamera_metadata_tag::ACAMERA_SCALER_AVAILABLE_STREAM_CONFIGURATIONS,
        INTS,
    )
    // SAFETY: as above.
    .map(|entry| yuv_sizes(unsafe { values(entry.data.i32_, entry.count) }));
    Ok(Camera {
        id,
        facing: match facing {
            Some(0) => Facing::Front,
            Some(1) => Facing::Back,
            _ => Facing::External,
        },
        sensor: sensor.unwrap_or(0),
        sizes: sizes.unwrap_or_default(),
    })
}

fn entry(
    about: &Owned<ffi::ACameraMetadata>,
    tag: ffi::acamera_metadata_tag,
    kind: u8,
) -> Option<ffi::ACameraMetadata_const_entry> {
    let mut entry = MaybeUninit::uninit();
    // SAFETY: the metadata is live and `entry` has room for one.
    let status =
        unsafe { ffi::ACameraMetadata_getConstEntry(about.get(), tag.0, entry.as_mut_ptr()) };
    if status != Status::ACAMERA_OK {
        return None;
    }
    // SAFETY: written, as the call answered OK.
    let entry = unsafe { entry.assume_init() };
    (entry.type_ == kind).then_some(entry)
}

/// # Safety
/// `data` holds `count` values that outlive the slice.
unsafe fn values<'a, T>(data: *const T, count: u32) -> &'a [T] {
    match usize::try_from(count) {
        // SAFETY: the caller's promise; not null was checked.
        Ok(count) if !data.is_null() => unsafe { std::slice::from_raw_parts(data, count) },
        _ => &[],
    }
}

fn devices(cameras: &[Camera]) -> Vec<MediaDevice> {
    cameras
        .iter()
        .enumerate()
        .map(|(at, camera)| {
            let before = cameras.iter().take(at);
            let same = before.filter(|other| other.facing == camera.facing).count();
            let label = match camera.facing {
                Facing::Front => tr!("Front camera"),
                Facing::Back => tr!("Back camera"),
                Facing::External => tr!("External camera"),
            };
            MediaDevice {
                id: device_id(&camera.id),
                label: if same == 0 {
                    label.to_owned()
                } else {
                    format!("{label} {}", same.saturating_add(1))
                },
                kind: MediaDeviceKind::VideoInput,
            }
        })
        .collect()
}

fn device_id(id: &CStr) -> String {
    format!("{ID_PREFIX}{}", id.to_string_lossy())
}

/// The numbers of the open cameras that have been taken away.
static LOST: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);

/// One opened camera's number.
struct Lost(usize);

impl Lost {
    fn is_lost(&self) -> bool {
        LOST.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&self.0)
    }
}

impl Drop for Lost {
    fn drop(&mut self) {
        LOST.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

fn lose(context: *mut c_void) {
    LOST.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(context.addr());
}

unsafe extern "C" fn disconnected(context: *mut c_void, _: *mut ffi::ACameraDevice) {
    lose(context);
}

unsafe extern "C" fn broke(context: *mut c_void, _: *mut ffi::ACameraDevice, error: c_int) {
    tracing::warn!(error, "the camera reported an error");
    lose(context);
}

const unsafe extern "C" fn ignore(_: *mut c_void, _: *mut ffi::ACameraCaptureSession) {}

/// A reader for the camera to fill, its window, and a word each time a picture arrives.
fn image_reader(
    width: i32,
    height: i32,
) -> Result<(ImageReader, ndk::native_window::NativeWindow, Receiver<()>), CameraError> {
    let media = |error: ndk::media_error::MediaError| failed(format!("image reader: {error}"));
    let mut reader =
        ImageReader::new(width, height, ImageFormat::YUV_420_888, IMAGES).map_err(media)?;
    let (arrive, arrived) = mpsc::sync_channel(1);
    reader
        .set_image_listener(Box::new(move |_| {
            // Full means the thread has not yet looked, and it takes the latest.
            let _ = arrive.try_send(());
        }))
        .map_err(media)?;
    let window = reader.window().map_err(media)?;
    Ok((reader, window, arrived))
}

/// The session that fills a window, and what it is made of. Fields drop in this order: the
/// session before what it was given.
struct Sending {
    _session: Owned<ffi::ACameraCaptureSession>,
    _session_callbacks: Box<ffi::ACameraCaptureSession_stateCallbacks>,
    _request: Owned<ffi::ACaptureRequest>,
    _target: Owned<ffi::ACameraOutputTarget>,
    _outputs: Owned<ffi::ACaptureSessionOutputContainer>,
    _output: Owned<ffi::ACaptureSessionOutput>,
}

impl Sending {
    /// # Safety
    /// `surface` is a window that outlives what is returned, and so does `device`.
    unsafe fn new(
        device: &Owned<ffi::ACameraDevice>,
        surface: *mut ffi::ANativeWindow,
        name: &str,
    ) -> Result<Self, CameraError> {
        // SAFETY: `..._free` frees the session output written.
        let output = unsafe {
            made(
                "making the output",
                name,
                ffi::ACaptureSessionOutput_free,
                |out| ffi::ACaptureSessionOutput_create(surface, out),
            )
        }?;
        // SAFETY: `..._free` frees the container written.
        let outputs = unsafe {
            made(
                "making the outputs",
                name,
                ffi::ACaptureSessionOutputContainer_free,
                |out| ffi::ACaptureSessionOutputContainer_create(out),
            )
        }?;
        // SAFETY: both are live.
        let status =
            unsafe { ffi::ACaptureSessionOutputContainer_add(outputs.get(), output.get()) };
        check(status, "adding the output", name)?;
        // SAFETY: the window is live, and `..._free` frees the target written.
        let target = unsafe {
            made(
                "making the target",
                name,
                ffi::ACameraOutputTarget_free,
                |out| ffi::ACameraOutputTarget_create(surface, out),
            )
        }?;
        // SAFETY: the device is live, and `ACaptureRequest_free` frees what is written.
        let request = unsafe {
            made(
                "making the request",
                name,
                ffi::ACaptureRequest_free,
                |out| {
                    ffi::ACameraDevice_createCaptureRequest(
                        device.get(),
                        ffi::ACameraDevice_request_template::TEMPLATE_RECORD,
                        out,
                    )
                },
            )
        }?;
        // SAFETY: both are live.
        let status = unsafe { ffi::ACaptureRequest_addTarget(request.get(), target.get()) };
        check(status, "adding the target", name)?;
        let session_callbacks = Box::new(ffi::ACameraCaptureSession_stateCallbacks {
            context: ptr::null_mut(),
            onClosed: Some(ignore),
            onReady: Some(ignore),
            onActive: Some(ignore),
        });
        // SAFETY: device, outputs and callbacks are live; the callbacks touch nothing, and
        // `..._close` closes the session written.
        let session = unsafe {
            made(
                "starting the session",
                name,
                ffi::ACameraCaptureSession_close,
                |out| {
                    ffi::ACameraDevice_createCaptureSession(
                        device.get(),
                        outputs.get(),
                        &raw const *session_callbacks,
                        out,
                    )
                },
            )
        }?;
        let mut requests = [request.get()];
        // SAFETY: the session is live, and `requests` holds the one live request counted.
        let status = unsafe {
            ffi::ACameraCaptureSession_setRepeatingRequest(
                session.get(),
                ptr::null_mut(),
                1,
                requests.as_mut_ptr(),
                ptr::null_mut(),
            )
        };
        check(status, "asking for pictures", name)?;
        Ok(Self {
            _session: session,
            _session_callbacks: session_callbacks,
            _request: request,
            _target: target,
            _outputs: outputs,
            _output: output,
        })
    }
}

/// A camera that is sending pictures. Fields drop in this order, and it matters: the session,
/// then the device, then what they wrote to, and the manager last.
struct Open {
    _sending: Sending,
    _device: Owned<ffi::ACameraDevice>,
    _device_callbacks: Box<ffi::ACameraDevice_StateCallbacks>,
    lost: Lost,
    _window: ndk::native_window::NativeWindow,
    reader: ImageReader,
    arrived: Receiver<()>,
    _manager: Owned<ffi::ACameraManager>,
    sensor: i32,
    facing: Facing,
}

impl Open {
    // The locals are made in the reverse of the order they must close, so a failure part way
    // closes them in order too.
    fn new(wanted: Option<String>) -> Result<Self, CameraError> {
        let manager = manager()?;
        let mut found = cameras(&manager)?.into_iter();
        let camera = match &wanted {
            None => found.next(),
            Some(wanted) => found.find(|camera| device_id(&camera.id) == *wanted),
        }
        .ok_or_else(|| CameraError::NotFound {
            device_id: wanted.unwrap_or_default(),
        })?;
        let name = device_id(&camera.id);
        let (width, height) =
            chosen_size(&camera.sizes).ok_or_else(|| failed("no picture size".to_owned()))?;
        let side = |side: u32| {
            i32::try_from(side).map_err(|_| failed(format!("picture side {side} is too long")))
        };
        let (reader, window, arrived) = image_reader(side(width)?, side(height)?)?;
        let surface = window.ptr().as_ptr();

        let lost = Lost(NEXT.fetch_add(1, Ordering::Relaxed));
        let mut device_callbacks = Box::new(ffi::ACameraDevice_StateCallbacks {
            context: ptr::without_provenance_mut(lost.0),
            onDisconnected: Some(disconnected),
            onError: Some(broke),
        });
        // SAFETY: manager, id and callbacks are live; the callbacks are boxed and outlive the
        // device, and `close_device` closes what is written.
        let device = unsafe {
            made("opening the camera", &name, close_device, |out| {
                ffi::ACameraManager_openCamera(
                    manager.get(),
                    camera.id.as_ptr().cast::<c_char>(),
                    &raw mut *device_callbacks,
                    out,
                )
            })
        }?;
        // SAFETY: the window is held beside the device for as long as both are used.
        let sending = unsafe { Sending::new(&device, surface, &name) }?;
        tracing::info!(camera = name, width, height, "camera capture started");
        Ok(Self {
            _sending: sending,
            _device: device,
            _device_callbacks: device_callbacks,
            lost,
            _window: window,
            reader,
            arrived,
            _manager: manager,
            sensor: camera.sensor,
            facing: camera.facing,
        })
    }
}
