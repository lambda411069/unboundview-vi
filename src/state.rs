//! State shared between the title's script tick, the input thread and the
//! render-thread final-view hook.
//!
//! Everything here is lock-free. The camera pose and the "reference" camera
//! rotation use a small seqlock so the render thread can never observe half a
//! pose.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};

/// A camera pose in the title's convention: Z is up and heading is in radians,
/// increasing counter-clockwise (the native rotation order 2 uses
/// `(pitch, roll, heading)`).
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub at: [f32; 3],
    pub heading: f32,
    pub pitch: f32,
    pub roll: f32,
    pub fov: f32,
}

impl Pose {
    pub fn finite(&self) -> bool {
        self.at.iter().all(|v| v.is_finite())
            && self.heading.is_finite()
            && self.pitch.is_finite()
            && self.roll.is_finite()
            && self.fov.is_finite()
    }
}

/// Seqlock-backed pose. Only the script tick stores; the script tick and the
/// render-thread view hook load.
pub struct PoseStore {
    seq: AtomicU32,
    x: AtomicU32,
    y: AtomicU32,
    z: AtomicU32,
    heading: AtomicU32,
    pitch: AtomicU32,
    roll: AtomicU32,
    fov: AtomicU32,
}

impl PoseStore {
    pub const fn new() -> Self {
        Self {
            seq: AtomicU32::new(0),
            x: AtomicU32::new(0),
            y: AtomicU32::new(0),
            z: AtomicU32::new(0),
            heading: AtomicU32::new(0),
            pitch: AtomicU32::new(0),
            roll: AtomicU32::new(0),
            fov: AtomicU32::new(55.0_f32.to_bits()),
        }
    }

    pub fn store(&self, pose: Pose) {
        let seq = self.seq.load(Ordering::SeqCst);
        self.seq.store(seq.wrapping_add(1), Ordering::SeqCst);
        self.x.store(pose.at[0].to_bits(), Ordering::SeqCst);
        self.y.store(pose.at[1].to_bits(), Ordering::SeqCst);
        self.z.store(pose.at[2].to_bits(), Ordering::SeqCst);
        self.heading.store(pose.heading.to_bits(), Ordering::SeqCst);
        self.pitch.store(pose.pitch.to_bits(), Ordering::SeqCst);
        self.roll.store(pose.roll.to_bits(), Ordering::SeqCst);
        self.fov.store(pose.fov.to_bits(), Ordering::SeqCst);
        self.seq.store(seq.wrapping_add(2), Ordering::SeqCst);
    }

    pub fn load(&self) -> Pose {
        loop {
            let start = self.seq.load(Ordering::SeqCst);
            if start & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let pose = Pose {
                at: [
                    f32::from_bits(self.x.load(Ordering::SeqCst)),
                    f32::from_bits(self.y.load(Ordering::SeqCst)),
                    f32::from_bits(self.z.load(Ordering::SeqCst)),
                ],
                heading: f32::from_bits(self.heading.load(Ordering::SeqCst)),
                pitch: f32::from_bits(self.pitch.load(Ordering::SeqCst)),
                roll: f32::from_bits(self.roll.load(Ordering::SeqCst)),
                fov: f32::from_bits(self.fov.load(Ordering::SeqCst)),
            };
            if self.seq.load(Ordering::SeqCst) == start {
                return pose;
            }
            std::hint::spin_loop();
        }
    }
}

impl Default for PoseStore {
    fn default() -> Self {
        Self::new()
    }
}

pub fn f32_load(value: &AtomicU32) -> f32 {
    f32::from_bits(value.load(Ordering::Relaxed))
}

pub fn f32_store(value: &AtomicU32, v: f32) {
    value.store(v.to_bits(), Ordering::Relaxed);
}

// ---- Mode and settings ----------------------------------------------------

/// The free camera is live. Read by the input callbacks, the script tick and the
/// render-thread view hook.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
/// A toggle action fired; the script tick consumes it.
pub static TOGGLE: AtomicBool = AtomicBool::new(false);
/// The mod is shutting down; stop touching the title.
pub static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// Use a native script camera.
pub static SCRIPT_CAMERA: AtomicBool = AtomicBool::new(true);
/// Block the game's script calls that would deactivate or stop our camera.
pub static GUARD_SWITCHES: AtomicBool = AtomicBool::new(true);
/// Override the title's final 3D view transform.
pub static VIEW_OVERRIDE: AtomicBool = AtomicBool::new(true);
/// Update the title's streaming/reflection focus to the free camera.
pub static FOCUS_STREAMING: AtomicBool = AtomicBool::new(true);
/// Draw the free-camera HUD.
pub static SHOW_HUD: AtomicBool = AtomicBool::new(true);

pub static MOVE_SPEED: AtomicU32 = AtomicU32::new(8.0_f32.to_bits());
pub static LOOK_SENSITIVITY: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

/// The script camera handle; 0 when there is none.
pub static CAM_HANDLE: AtomicU32 = AtomicU32::new(0);

/// Smoothed world velocity of the free camera, for movement and streaming focus.
pub static VEL_X: AtomicU32 = AtomicU32::new(0);
pub static VEL_Y: AtomicU32 = AtomicU32::new(0);
pub static VEL_Z: AtomicU32 = AtomicU32::new(0);

// ---- Input accumulates on the input thread and is consumed by the tick ----

pub static MOUSE_DX: AtomicI32 = AtomicI32::new(0);
pub static MOUSE_DY: AtomicI32 = AtomicI32::new(0);
/// Positive when the wheel is scrolled up.
pub static MOUSE_WHEEL: AtomicI32 = AtomicI32::new(0);

pub static PAD_LX: AtomicU32 = AtomicU32::new(0);
pub static PAD_LY: AtomicU32 = AtomicU32::new(0);
pub static PAD_RX: AtomicU32 = AtomicU32::new(0);
pub static PAD_RY: AtomicU32 = AtomicU32::new(0);
pub static PAD_LT: AtomicU32 = AtomicU32::new(0);
pub static PAD_RT: AtomicU32 = AtomicU32::new(0);

// ---- Camera state ---------------------------------------------------------

/// The free camera's pose, including its own FOV. Its `roll` is always 0.
pub static POSE: PoseStore = PoseStore::new();
/// The title camera's current rotation. A final-view override maps its three
/// basis rows by matching them to these axes; a mismatch falls back to the
/// fixed [right, forward, up] row order.
pub static REFERENCE: PoseStore = PoseStore::new();

/// Internal streaming focus was successfully applied at least once.
pub static FOCUS_APPLIED: AtomicBool = AtomicBool::new(false);

// ---- Diagnostics ----------------------------------------------------------

pub static VIEW_WRITES: AtomicU64 = AtomicU64::new(0);
pub static VIEW_SKIPS: AtomicU64 = AtomicU64::new(0);
