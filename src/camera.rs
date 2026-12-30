//! Title-facing camera work for GTA VI 1.0.2.1 (image offsets are RVAs).
//!
//! Two independent mechanisms keep the camera free:
//!
//! 1. A native script camera is created, posed and activated every tick. The
//!    title's own script calls that would switch cameras or stop script-camera
//!    rendering are skipped through ABI 1.6 native watches. This is the same
//!    mechanism the launcher's own camera flight uses, plus guards.
//! 2. The single caller of the final 3D-view evaluator (+0xF603F0) is hooked so
//!    the transform the renderer actually uses is rewritten from the free
//!    camera's pose. This covers cutscenes and engine-side camera switches that
//!    never go through a script native.
//!
//! Both are optional at runtime (settings). The script camera is also optional:
//! when it cannot be created the final-view path alone still detaches the view.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use pengvin_mod::detours::{DetourDesc, HOOK_OK};
use pengvin_mod::native_watch::NativeWatchDesc;
use pengvin_mod::{Host, LogLevel};

use crate::state::{
    ACTIVE, CAM_HANDLE, FOCUS_APPLIED, FOCUS_STREAMING, GUARD_SWITCHES, POSE, Pose, REFERENCE,
    SCRIPT_CAMERA, VIEW_OVERRIDE, VIEW_SKIPS, VIEW_WRITES,
};

// ---- Title constants (build 1.0.2.1) --------------------------------------

const EVALUATE_RVA: usize = 0x00F6_03F0;
/// PE timestamp of the 1.0.2.1 build these offsets were taken from.
const TITLE_TIMESTAMP: u32 = 1_794_606_036;
/// First 19 bytes (whole instructions) of the final-view evaluator:
/// push r15/r14/r13/r12/rsi/rdi/rbp/rbx; sub rsp, 0x88.
const EVALUATE_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x88,
    0x00, 0x00, 0x00,
];

/// Camera streaming/reflection focus used by the launcher's camera flight.
const FOCUS_RVA: usize = 0x275_FF60;
const FOCUS_BYTES: [u8; 11] = [
    0xC7, 0x05, 0xB6, 0x6F, 0x3F, 0x08, 0x02, 0x00, 0x00, 0x00, 0xC5,
];
const CLEAR_FOCUS_RVA: usize = 0x588_5500;
const CLEAR_FOCUS_BYTES: [u8; 11] = [
    0xC7, 0x05, 0x16, 0x1A, 0x2D, 0x05, 0x00, 0x00, 0x00, 0x00, 0xC3,
];

/// Global byte the title's script-camera creation checks. It is 0 in normal
/// play and must be 1 for the create call.
const CREATE_ALLOWED_RVA: usize = 0x0AB7_F998;

/// Default scripted-camera metadata hash (the title's "default" camera).
const DEFAULT_SCRIPTED_CAMERA: u32 = 0x0192_86A9;

// Native hashes for title 1.0.2.1 (all verified against its native catalog).
const H_CREATE_CAMERA: u64 = 0x15B9_93B9_A832_0786;
const H_SET_CAM_COORD: u64 = 0x611B_6219_0611_82BE;
const H_SET_CAM_ROT: u64 = 0xF528_78E6_9C20_597E;
const H_SET_CAM_FOV: u64 = 0x7726_2BD6_D899_91A6;
const H_SET_CAM_ACTIVE: u64 = 0x9EC7_FF37_78D6_A435;
const H_SET_CAM_ACTIVE_WITH_INTERP: u64 = 0x783E_5370_74EA_51D6;
const H_RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
const H_STOP_RENDERING_CATCH_UP: u64 = 0x30F1_AEAC_7383_8008;
const H_STOP_RENDERING_BLEND: u64 = 0xEE35_B42D_B169_C5D0;
const H_DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;
const H_DOES_CAM_EXIST: u64 = 0x89B0_28FB_EAC5_2BA8;
const H_IS_CAM_ACTIVE: u64 = 0xE7EF_4719_9C10_3381;
const H_IS_CAM_RENDERING: u64 = 0x3AC9_2C60_BBEA_0759;
const H_GET_FINAL_RENDERED_CAM_COORD: u64 = 0x13D4_BE90_ACAD_1FDA;
const H_GET_FINAL_RENDERED_CAM_ROT: u64 = 0x7A22_D935_9FD9_7A42;
const H_GET_FINAL_RENDERED_CAM_FOV: u64 = 0xE1AF_7095_FB50_8868;
const H_GET_GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF;
const H_GET_GAMEPLAY_CAM_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
const H_GET_GAMEPLAY_CAM_FOV: u64 = 0x3113_91AF_0956_91A5;

const WATCHED_CAMERA_NATIVES: [(u64, &str); 5] = [
    (H_SET_CAM_ACTIVE, "SET_CAM_ACTIVE"),
    (H_SET_CAM_ACTIVE_WITH_INTERP, "SET_CAM_ACTIVE_WITH_INTERP"),
    (H_RENDER_SCRIPT_CAMS, "RENDER_SCRIPT_CAMS"),
    (H_STOP_RENDERING_CATCH_UP, "STOP_RENDERING_SCRIPT_CAMS_USING_CATCH_UP"),
    (H_STOP_RENDERING_BLEND, "_STOP_RENDERING_SCRIPT_CAMS_USING_BLEND"),
];

pub const MIN_FOV: f32 = 10.0;
pub const MAX_FOV: f32 = 130.0;
const DEFAULT_FOV: f32 = 55.0;

// ---- Installation ---------------------------------------------------------

pub struct Installed {
    /// The final-view evaluator detour is live.
    pub evaluate: bool,
    /// Number of native watches registered.
    pub watchers: usize,
    /// The title's internal streaming focus function matched this build.
    pub focus: bool,
}

static EVALUATE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FOCUS_ADDR: AtomicUsize = AtomicUsize::new(0);
static CLEAR_FOCUS_ADDR: AtomicUsize = AtomicUsize::new(0);
static FOCUS_FAULT: AtomicBool = AtomicBool::new(false);
/// Verified address of the script-camera creation gate, or 0 when the build is not matched.
static CREATE_ALLOWED_ADDR: AtomicUsize = AtomicUsize::new(0);
static WATCHES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Installs the final-view detour, the camera-switch watchers and verifies the
/// streaming-focus entry points. Called once from `NativeMod::register`.
pub fn install(host: &Host) -> Installed {
    let mut installed = Installed { evaluate: false, watchers: 0, focus: false };
    let base = host.title_base();
    let image = host.title_image_size() as usize;
    if base == 0 || image == 0 {
        host.log(LogLevel::Warn, "unboundview-vi: title image base is not available yet");
        return installed;
    }
    let timestamp = host.title_timestamp();
    if timestamp != TITLE_TIMESTAMP {
        host.log(
            LogLevel::Warn,
            &format!(
                "unboundview-vi: title timestamp {timestamp} is not the supported 1.0.2.1 build ({TITLE_TIMESTAMP}); internal camera offsets will not be used"
            ),
        );
    } else if let Some(addr) = image_addr(base, image, CREATE_ALLOWED_RVA, 1) {
        CREATE_ALLOWED_ADDR.store(addr, Ordering::Release);
    }

    // Final-view evaluator. Verify the whole prologue ourselves so a different
    // title build is reported with the bytes that differ.
    if let Some(addr) = image_addr(base, image, EVALUATE_RVA, EVALUATE_PROLOGUE.len()) {
        let mut bytes = [0u8; 19];
        if host.memory().read(addr, &mut bytes) && bytes == EVALUATE_PROLOGUE {
            let detours = host.raw().detours;
            let mut handle = 0u64;
            let desc = DetourDesc {
                size: std::mem::size_of::<DetourDesc>() as u32,
                flags: 0,
                target: addr,
                expected: EVALUATE_PROLOGUE.as_ptr(),
                expected_len: EVALUATE_PROLOGUE.len(),
                detour: evaluate_detour as *const () as usize,
                out_original: EVALUATE_ORIGINAL.as_ptr(),
            };
            // SAFETY: the target bytes were checked above; the outputs and the
            // detour function live for the process.
            let rc = unsafe { (detours.install)(detours.ctx, &desc, &mut handle) };
            if rc == HOOK_OK && handle != 0 {
                installed.evaluate = true;
                host.log(
                    LogLevel::Info,
                    &format!("unboundview-vi: final-view evaluator hooked at +{EVALUATE_RVA:#x} (handle {handle})"),
                );
            } else {
                host.log(
                    LogLevel::Warn,
                    &format!(
                        "unboundview-vi: final-view hook refused (code {rc}, handle {handle}); the script camera is the only path"
                    ),
                );
            }
        } else {
            host.log(
                LogLevel::Warn,
                &format!(
                    "unboundview-vi: title build does not match the final-view prologue; view override disabled (bytes {bytes:02x?})"
                ),
            );
        }
    }

    if let Some(addr) = image_addr(base, image, FOCUS_RVA, FOCUS_BYTES.len()) {
        let mut bytes = [0u8; 11];
        if host.memory().read(addr, &mut bytes) && bytes == FOCUS_BYTES {
            FOCUS_ADDR.store(addr, Ordering::Release);
            installed.focus = true;
        }
    }
    if let Some(addr) = image_addr(base, image, CLEAR_FOCUS_RVA, CLEAR_FOCUS_BYTES.len()) {
        let mut bytes = [0u8; 11];
        if host.memory().read(addr, &mut bytes) && bytes == CLEAR_FOCUS_BYTES {
            CLEAR_FOCUS_ADDR.store(addr, Ordering::Release);
        }
    }
    if !installed.focus {
        host.log(
            LogLevel::Warn,
            "unboundview-vi: title streaming focus does not match this build; the world may stream around the player instead",
        );
    }

    installed.watchers = install_watchers(host);
    host.log(
        LogLevel::Info,
        &format!(
            "unboundview-vi: ready (view override={}, streaming focus={}, camera-switch watches={}/5)",
            installed.evaluate,
            installed.focus,
            installed.watchers
        ),
    );
    installed
}

fn image_addr(base: usize, image: usize, rva: usize, len: usize) -> Option<usize> {
    rva.checked_add(len).filter(|end| *end <= image)?;
    base.checked_add(rva)
}

fn install_watchers(host: &Host) -> usize {
    let api = host.raw().native_watch;
    let mut handles = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    let mut installed = 0usize;
    for (hash, name) in WATCHED_CAMERA_NATIVES {
        if !host.natives().exists(hash) {
            host.log(LogLevel::Warn, &format!("unboundview-vi: native {name} is missing; cannot watch it"));
            continue;
        }
        let desc = NativeWatchDesc {
            size: std::mem::size_of::<NativeWatchDesc>() as u32,
            hash,
            pre: Some(guard_switch),
            post: None,
            user: 0,
        };
        // SAFETY: the descriptor is valid for this synchronous registration call.
        let handle = unsafe { (api.watch)(api.ctx, &desc) };
        if handle == 0 {
            host.log(
                LogLevel::Warn,
                &format!("unboundview-vi: could not watch {name}; a script can still switch the camera"),
            );
        } else {
            handles.push(handle);
            installed += 1;
        }
    }
    installed
}

/// Pre-hook for script calls that would take the view away. Returning `true`
/// skips the native; the host calls made by this mod do not pass through the
/// script interpreter and are not watched.
///
/// Only calls that actually take or stop the camera are skipped. Harmless
/// deactivations of a script's own camera and RENDER_SCRIPT_CAMS(true) are let
/// through so the title's script state changes as little as possible.
unsafe extern "C" fn guard_switch(
    _user: usize,
    hash: u64,
    args: *const u64,
    argc: u32,
    _results: *mut u64,
) -> bool {
    if !(ACTIVE.load(Ordering::Acquire)
        && GUARD_SWITCHES.load(Ordering::Acquire)
        && SCRIPT_CAMERA.load(Ordering::Acquire))
    {
        return false;
    }
    let ours = CAM_HANDLE.load(Ordering::Acquire);
    if ours == 0 {
        return false;
    }
    let arg = |index: u32| -> Option<u64> {
        if args.is_null() || index >= argc {
            None
        } else {
            // SAFETY: the interpreter loaned `argc` argument cells for this call.
            Some(unsafe { args.add(index as usize).read_unaligned() })
        }
    };
    match hash {
        H_SET_CAM_ACTIVE => {
            // Skip activating another camera or deactivating ours. Let a
            // deactivation of some other camera through.
            let Some(cam) = arg(0).map(|v| v as u32) else {
                return false;
            };
            let Some(active) = arg(1).map(|v| v & 0xFF != 0) else {
                return false;
            };
            (cam != ours && active) || (cam == ours && !active)
        }
        H_SET_CAM_ACTIVE_WITH_INTERP => {
            // Never blend to a different camera; blending to ours is harmless.
            arg(0).is_some_and(|v| v as u32 != ours)
        }
        H_RENDER_SCRIPT_CAMS => {
            // Stopping script-camera rendering would hand the view back.
            arg(0).is_some_and(|v| v & 0xFF == 0)
        }
        H_STOP_RENDERING_CATCH_UP | H_STOP_RENDERING_BLEND => true,
        _ => true,
    }
}

/// Ends this mod's native watches. Safe to call from shutdown.
pub fn unwatch(host: &Host) {
    let api = host.raw().native_watch;
    let mut handles = WATCHES.lock().unwrap_or_else(|e| e.into_inner());
    for handle in handles.drain(..) {
        // SAFETY: plain value; the host ignores an unknown/already-ended watch.
        let _ = unsafe { (api.unwatch)(api.ctx, handle) };
    }
}

// ---- Current title camera -------------------------------------------------

/// A camera position/rotation/FOV from the title's final rendered camera,
/// falling back to the gameplay camera. `roll` is preserved in the returned
/// pose so the final-view hook can match the title's basis rows, but the free
/// camera itself flies with roll 0.
pub fn current_pose(host: &Host) -> Option<Pose> {
    for (coord, rot, fov) in [
        (H_GET_FINAL_RENDERED_CAM_COORD, H_GET_FINAL_RENDERED_CAM_ROT, H_GET_FINAL_RENDERED_CAM_FOV),
        (H_GET_GAMEPLAY_CAM_COORD, H_GET_GAMEPLAY_CAM_ROT, H_GET_GAMEPLAY_CAM_FOV),
    ] {
        if let Some(pose) = read_camera(host, coord, rot, fov) {
            return Some(pose);
        }
    }
    None
}

fn read_camera(host: &Host, coord: u64, rot: u64, fov: u64) -> Option<Pose> {
    let natives = host.natives();
    if !natives.exists(coord) || !natives.exists(rot) {
        return None;
    }
    // SAFETY: the camera getters return a packed Vec3 in two result cells.
    let c = unsafe { natives.call::<2>(coord, &[]) }?;
    // SAFETY: the rotation getter takes rotation order 2 and returns a packed Vec3.
    let r = unsafe { natives.call::<2>(rot, &[2]) }?;
    let at = unpack_vec(c);
    let [pitch, roll, heading] = unpack_vec(r);
    if !at.iter().all(|v| v.is_finite())
        || !pitch.is_finite()
        || !roll.is_finite()
        || !heading.is_finite()
        || at.iter().all(|v| v.abs() < 1.0e-4)
    {
        return None;
    }
    let fov = if natives.exists(fov) {
        // SAFETY: the getter returns one 32-bit float cell.
        unsafe { natives.call::<1>(fov, &[]) }
            .and_then(|v| sane_fov(f32::from_bits(v[0] as u32)))
            .unwrap_or(DEFAULT_FOV)
    } else {
        DEFAULT_FOV
    };
    Some(Pose { at, heading, pitch, roll, fov })
}

/// Reads the title's current rendered camera rotation, or None before one exists.
pub fn current_rotation(host: &Host) -> Option<[f32; 3]> {
    let natives = host.natives();
    for hash in [H_GET_FINAL_RENDERED_CAM_ROT, H_GET_GAMEPLAY_CAM_ROT] {
        if !natives.exists(hash) {
            continue;
        }
        // SAFETY: rotation order 2, packed Vec3 results.
        if let Some(r) = unsafe { natives.call::<2>(hash, &[2]) } {
            let rot = unpack_vec(r);
            if rot.iter().all(|v| v.is_finite()) {
                return Some(rot);
            }
        }
    }
    None
}

/// Updates the reference axes used by the final-view hook to the title camera's
/// current rotation. If no camera can be read, the free camera's own axes are a
/// harmless fallback.
pub fn refresh_reference(host: &Host) {
    let pose = POSE.load();
    let reference = if let Some([pitch, roll, heading]) = current_rotation(host) {
        Pose { at: [0.0; 3], heading, pitch, roll, fov: 0.0 }
    } else {
        Pose { at: [0.0; 3], heading: pose.heading, pitch: pose.pitch, roll: 0.0, fov: 0.0 }
    };
    REFERENCE.store(reference);
}

fn sane_fov(v: f32) -> Option<f32> {
    if !v.is_finite() {
        return None;
    }
    let degrees = if (5.0..=170.0).contains(&v) {
        v
    } else if (0.05..=3.2).contains(&v) {
        v.to_degrees()
    } else {
        return None;
    };
    Some(degrees.clamp(MIN_FOV, MAX_FOV))
}

fn unpack_vec(v: [u64; 2]) -> [f32; 3] {
    [
        f32::from_bits(v[0] as u32),
        f32::from_bits((v[0] >> 32) as u32),
        f32::from_bits(v[1] as u32),
    ]
}

fn pack_vec(v: [f32; 3]) -> [u64; 2] {
    [
        u64::from(v[0].to_bits()) | (u64::from(v[1].to_bits()) << 32),
        u64::from(v[2].to_bits()),
    ]
}

// ---- Script camera --------------------------------------------------------

/// Creates an inactive script camera, temporarily flipping the title's
/// "script camera creation allowed" byte when needed.
pub fn create(host: &Host) -> Option<u32> {
    let natives = host.natives();
    if !natives.exists(H_CREATE_CAMERA) {
        return None;
    }
    let allow = CREATE_ALLOWED_ADDR.load(Ordering::Acquire);
    let mut saved = [0u8; 1];
    let readable = allow != 0 && host.memory().read(allow, &mut saved);
    let changed = readable
        && saved[0] == 0
        // SAFETY: this byte is the verified 1.0.2.1 camera-create gate and is
        // restored immediately after the single create call below.
        && unsafe { host.memory().write(allow, &[1]) };
    // SAFETY: called on the script tick thread. The handle is not made active.
    let created = unsafe {
        natives.call::<1>(H_CREATE_CAMERA, &[u64::from(DEFAULT_SCRIPTED_CAMERA), 0])
    };
    if changed {
        // SAFETY: restore the byte read just above.
        unsafe { host.memory().write(allow, &saved) };
    }
    match created {
        Some(r) => {
            let handle = r[0] as u32;
            (handle != 0).then_some(handle)
        }
        None => None,
    }
}

/// True while `handle` is a live script camera.
pub fn exists(host: &Host, handle: u32) -> bool {
    let natives = host.natives();
    if handle == 0 || !natives.exists(H_DOES_CAM_EXIST) {
        return false;
    }
    // SAFETY: DOES_CAM_EXIST returns a BOOL cell.
    unsafe { natives.call::<1>(H_DOES_CAM_EXIST, &[u64::from(handle)]) }
        .is_some_and(|v| v[0] & 0xFF != 0)
}

/// Poses our script camera, sets its FOV and re-asserts that it is active and
/// the script-camera renderer is on.
pub fn apply(host: &Host, handle: u32, pose: &Pose) -> bool {
    if handle == 0 {
        return false;
    }
    let natives = host.natives();
    let position = pack_vec(pose.at);
    let rotation = pack_vec([pose.pitch, 0.0, pose.heading]);
    let fov = if pose.fov.is_finite() { pose.fov.clamp(MIN_FOV, MAX_FOV) } else { DEFAULT_FOV };
    let cam = u64::from(handle);
    // SAFETY: called on the script tick thread with our live handle. The
    // argument layouts are the verified 1.0.2.1 ones. Do not short-circuit:
    // the active/rendering flags must be re-asserted even if one setter fails.
    unsafe {
        let mut ok = natives.call_void(H_SET_CAM_COORD, &[cam, position[0], position[1], 1]);
        ok &= natives.call_void(H_SET_CAM_ROT, &[cam, rotation[0], rotation[1], 2, 0]);
        ok &= natives.call_void(H_SET_CAM_FOV, &[cam, u64::from(fov.to_bits())]);
        ok &= natives.call_void(H_SET_CAM_ACTIVE, &[cam, 1]);
        ok &= natives.call_void(H_RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
        ok
    }
}

/// Stops script-camera rendering, deactivates our camera and destroys it.
pub fn release(host: &Host, handle: u32) {
    if handle == 0 {
        return;
    }
    let natives = host.natives();
    let cam = u64::from(handle);
    // SAFETY: called on the script tick thread with our live handle.
    unsafe {
        natives.call_void(H_RENDER_SCRIPT_CAMS, &[0, 0, 0, 0, 0, 0]);
        natives.call_void(H_SET_CAM_ACTIVE, &[cam, 0]);
        natives.call_void(H_DESTROY_CAM, &[cam, 1]);
    }
}

/// Diagnostics for the title's camera state.
pub fn state(host: &Host, handle: u32) -> (bool, bool) {
    let natives = host.natives();
    let active = natives
        .exists(H_IS_CAM_ACTIVE)
        // SAFETY: BOOL-returning native.
        && unsafe { natives.call::<1>(H_IS_CAM_ACTIVE, &[u64::from(handle)]) }
            .is_some_and(|v| v[0] & 0xFF != 0);
    let rendering = natives
        .exists(H_IS_CAM_RENDERING)
        // SAFETY: BOOL-returning native.
        && unsafe { natives.call::<1>(H_IS_CAM_RENDERING, &[u64::from(handle)]) }
            .is_some_and(|v| v[0] & 0xFF != 0);
    (active, rendering)
}

// ---- Streaming focus ------------------------------------------------------

#[repr(C, align(16))]
struct Float4([f32; 4]);

pub fn focus_ready() -> bool {
    FOCUS_ADDR.load(Ordering::Acquire) != 0
}

/// Tells the title to stream, cull and reflect around the free camera. The
/// original flight route calls the same function with position and velocity.
pub fn apply_focus(host: &Host, at: [f32; 3], velocity: [f32; 3]) {
    if !FOCUS_STREAMING.load(Ordering::Acquire) {
        return;
    }
    let addr = FOCUS_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return;
    }
    let position = Float4([at[0], at[1], at[2], 0.0]);
    let velocity = Float4([velocity[0], velocity[1], velocity[2], 0.0]);
    // SAFETY: both arguments are 16-byte aligned and live for this synchronous
    // call; the entry bytes and its semantics were checked at install.
    let result = unsafe {
        host.memory().call_win64(
            addr,
            &[
                (&raw const position) as usize as u64,
                (&raw const velocity) as usize as u64,
            ],
        )
    };
    match result {
        Ok(_) => FOCUS_APPLIED.store(true, Ordering::Release),
        Err(signal) => {
            if !FOCUS_FAULT.swap(true, Ordering::AcqRel) {
                host.log(
                    LogLevel::Warn,
                    &format!("unboundview-vi: streaming focus faulted ({signal}); leaving the title's focus alone"),
                );
            }
        }
    }
}

/// Returns the title's streaming focus to its normal behavior.
pub fn clear_focus(host: &Host) {
    if !FOCUS_APPLIED.swap(false, Ordering::AcqRel) {
        return;
    }
    let addr = CLEAR_FOCUS_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return;
    }
    // SAFETY: the entry bytes were checked at install; no arguments.
    let _ = unsafe { host.memory().call_win64(addr, &[]) };
}

// ---- Final-view evaluator -------------------------------------------------

type Evaluate = extern "win64" fn(usize, usize);

/// Runs the title's evaluator and then replaces its 3D view transform with the
/// free camera's. Replacing after the original keeps the title's own projection,
/// viewport, fades and render targets.
extern "win64" fn evaluate_detour(context: usize, view: usize) {
    let original = EVALUATE_ORIGINAL.load(Ordering::Acquire);
    if original == 0 {
        // The host promises the original is stored before the jump goes live.
        for _ in 0..1_000_000 {
            std::hint::spin_loop();
        }
        return;
    }
    // SAFETY: the host built this trampoline for the checked Win64 function.
    let original: Evaluate = unsafe { std::mem::transmute(original) };
    original(context, view);

    if ACTIVE.load(Ordering::Acquire)
        && VIEW_OVERRIDE.load(Ordering::Acquire)
        && view >= 0x1_0000
    {
        let pose = POSE.load();
        if pose.finite() {
            let reference = REFERENCE.load();
            if rewrite_view(view, &pose, &reference) {
                VIEW_WRITES.fetch_add(1, Ordering::Relaxed);
            } else {
                VIEW_SKIPS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn read_f32(bytes: &[u8], at: usize) -> f32 {
    f32::from_bits(read_u32(bytes, at))
}

/// The title's camera basis in row order [right, forward, up] for rotation
/// order 2. `roll` is normally 0 for the free camera.
fn basis(pitch: f32, roll: f32, heading: f32) -> [[f32; 3]; 3] {
    let ((sp, cp), (sr, cr), (sh, ch)) =
        (pitch.sin_cos(), roll.sin_cos(), heading.sin_cos());
    let right = [ch * cr - sh * sp * sr, sh * cr + ch * sp * sr, -cp * sr];
    let forward = [-sh * cp, ch * cp, sp];
    let up = [ch * sr + sh * sp * cr, sh * sr - ch * sp * cr, cp * cr];
    [right, forward, up]
}

/// The horizontal plane's right and forward axes for a free-camera heading and
/// pitch (roll is always 0). Used by the movement integrator.
pub fn move_axes(heading: f32, pitch: f32) -> ([f32; 3], [f32; 3]) {
    let [right, forward, _up] = basis(pitch, 0.0, heading);
    (right, forward)
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02 && (a[2] - b[2]).abs() < 0.02
}

fn orthonormal(rows: &[[f32; 3]; 3]) -> bool {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    rows.iter().all(|row| {
        let n = dot(*row, *row);
        n.is_finite() && (0.75..=1.35).contains(&n)
    }) && (0..3).all(|i| {
        (i + 1..3).all(|j| {
            let d = dot(rows[i], rows[j]);
            d.is_finite() && d.abs() < 0.25
        })
    })
}

fn packed_position([x, y, z]: [f32; 3]) -> Option<[u32; 4]> {
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return None;
    }
    let cell_x = (x / 32.0).trunc();
    let cell_y = (y / 32.0).trunc();
    let fits = |v: f32| (f32::from(i16::MIN)..=f32::from(i16::MAX)).contains(&v);
    if !fits(cell_x) || !fits(cell_y) {
        return None;
    }
    let packed_x = x - cell_x * 32.0;
    let packed_y = y - cell_y * 32.0;
    Some([
        packed_x.to_bits(),
        packed_y.to_bits(),
        z.to_bits(),
        u32::from(cell_x as i16 as u16) | (u32::from(cell_y as i16 as u16) << 16),
    ])
}

/// Rewrites the 64-byte view transform at `address`. The title lays it out as
/// three 16-byte basis rows followed by a packed position. The fourth word of
/// each row is left alone.
fn rewrite_view(address: usize, pose: &Pose, reference: &Pose) -> bool {
    let mut view = [0u8; 64];
    // SAFETY: `address` is the evaluator's stack output, at least 64 bytes.
    unsafe { std::ptr::copy_nonoverlapping(address as *const u8, view.as_mut_ptr(), 64) };

    let mut rows = [[0.0f32; 3]; 3];
    for (r, row) in rows.iter_mut().enumerate() {
        for c in 0..3 {
            row[c] = read_f32(&view, r * 16 + c * 4);
        }
        if row.iter().any(|v| !v.is_finite()) {
            return false;
        }
    }
    if !orthonormal(&rows) {
        return false;
    }

    let new_axes = basis(pose.pitch, 0.0, pose.heading);
    let old_axes = basis(reference.pitch, reference.roll, reference.heading);
    let mut map = [usize::MAX; 3];
    let mut used = [false; 3];
    for (row, slot) in map.iter_mut().enumerate() {
        for (axis, old) in old_axes.iter().enumerate() {
            if !used[axis] && close(rows[row], *old) {
                *slot = axis;
                used[axis] = true;
                break;
            }
        }
    }
    if used.iter().all(|u| *u) {
        // The current view matched the title camera's axes (in any row order):
        // replace each row with the same axis from the free camera.
        for row in 0..3 {
            let axis = new_axes[map[row]];
            for c in 0..3 {
                view[row * 16 + c * 4..row * 16 + c * 4 + 4]
                    .copy_from_slice(&axis[c].to_le_bytes());
            }
        }
    } else {
        // Fallback to the title's fixed layout: right, forward, up.
        for row in 0..3 {
            let axis = new_axes[row];
            for c in 0..3 {
                view[row * 16 + c * 4..row * 16 + c * 4 + 4]
                    .copy_from_slice(&axis[c].to_le_bytes());
            }
        }
    }

    let Some(position) = packed_position(pose.at) else {
        return false;
    };
    for (value, chunk) in position.iter().zip(view[48..].chunks_exact_mut(4)) {
        chunk.copy_from_slice(&value.to_le_bytes());
    }

    // SAFETY: the same stack output; no other thread writes it during this call.
    unsafe { std::ptr::copy_nonoverlapping(view.as_ptr(), address as *mut u8, 64) };
    true
}

// ---- Tests ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn identity_view() -> [u8; 64] {
        let mut bytes = [0u8; 64];
        let axes = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for (r, axis) in axes.iter().enumerate() {
            for c in 0..3 {
                bytes[r * 16 + c * 4..r * 16 + c * 4 + 4]
                    .copy_from_slice(&axis[c].to_le_bytes());
            }
            bytes[r * 16 + 12..r * 16 + 16].copy_from_slice(&99.0f32.to_le_bytes());
        }
        bytes[48..64].copy_from_slice(&[0u8; 16]);
        bytes
    }

    fn write_and_rewrite(pose: &Pose, reference: &Pose) -> [u8; 64] {
        let mut view = identity_view();
        let address = view.as_mut_ptr() as usize;
        assert!(rewrite_view(address, pose, reference));
        view
    }

    #[test]
    fn basis_matches_the_title_heading_convention() {
        let [right, forward, up] = basis(0.0, 0.0, 0.0);
        assert_eq!(right, [1.0, 0.0, 0.0]);
        assert_eq!(forward, [0.0, 1.0, 0.0]);
        assert_eq!(up, [0.0, 0.0, 1.0]);

        let [right, forward, _up] = basis(0.0, 0.0, -90.0_f32.to_radians());
        assert!(right[1] < -0.999);
        assert!(forward[0] > 0.999);
    }

    #[test]
    fn packed_position_round_trips_the_title_encoding() {
        let packed = packed_position([100.0, -50.0, 12.5]).unwrap();
        // The title splits with truncation toward zero: -50 / 32 -> cell -1,
        // local y becomes -18.
        assert_eq!(packed[0], 4.0f32.to_bits());
        assert_eq!(packed[1], (-18.0f32).to_bits());
        assert_eq!(packed[2], 12.5f32.to_bits());
        assert_eq!(packed[3] as i16, 3);
        assert_eq!((packed[3] >> 16) as i16, -1);
    }

    #[test]
    fn rewrite_replaces_rows_and_keeps_fourth_words() {
        let pose = Pose {
            at: [100.0, -50.0, 12.5],
            heading: -90.0_f32.to_radians(),
            pitch: 0.0,
            roll: 0.0,
            fov: 55.0,
        };
        let reference = Pose { at: [0.0; 3], heading: 0.0, pitch: 0.0, roll: 0.0, fov: 0.0 };
        let view = write_and_rewrite(&pose, &reference);
        for r in 0..3 {
            assert_eq!(read_f32(&view, r * 16 + 12), 99.0);
        }
        assert_eq!(read_u32(&view, 48), 4.0f32.to_bits());
        assert_eq!(read_u32(&view, 52), (-18.0f32).to_bits());
        assert_eq!(read_u32(&view, 56), 12.5f32.to_bits());
    }

    #[test]
    fn rewrite_follows_the_row_mapping_when_axes_are_permuted() {
        let pose = Pose {
            at: [0.0; 3],
            heading: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 55.0,
        };
        let reference = Pose { at: [0.0; 3], heading: 0.0, pitch: 0.0, roll: 0.0, fov: 0.0 };
        // Put the three rows in a different order: forward, up, right.
        let mut view = identity_view();
        let rows = [
            [0.0f32, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
        ];
        for (r, row) in rows.iter().enumerate() {
            for c in 0..3 {
                view[r * 16 + c * 4..r * 16 + c * 4 + 4].copy_from_slice(&row[c].to_le_bytes());
            }
        }
        let address = view.as_mut_ptr() as usize;
        assert!(rewrite_view(address, &pose, &reference));
        // Rows remain the same because the free camera has identity axes too.
        for r in 0..3 {
            for c in 0..3 {
                assert_eq!(read_f32(&view, r * 16 + c * 4), rows[r][c]);
            }
        }
    }

    #[test]
    fn rewrite_refuses_a_non_camera_transform() {
        let mut view = [0u8; 64];
        let address = view.as_mut_ptr() as usize;
        let pose = Pose {
            at: [0.0; 3],
            heading: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 55.0,
        };
        let reference = pose;
        assert!(!rewrite_view(address, &pose, &reference));
    }
}
