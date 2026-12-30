//! UnboundView VI - a native PengVIn mod for GTA VI 1.0.2.1.
//!
//! The camera is detached from the player and flown independently. It combines
//! a native script camera with a final-view transform override, so cutscenes,
//! photo mode, first person and engine-side camera switches cannot take the
//! view back while the mod is active. Input is captured exclusively; no title
//! state (player death, ragdoll, vehicle, cutscene, pause menu) gates it.

mod camera;
mod state;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use pengvin_mod::actions::{ActionId, KeyChord, PadChord};
use pengvin_mod::config::ConfigId;
use pengvin_mod::input::{
    BLOCK_ALL_PAD, BLOCK_KEYBOARD, BLOCK_MOUSE, PAD_LEFT_SHOULDER, PAD_RIGHT_THUMB, Pad,
    VK_A, VK_D, VK_ESCAPE, VK_F8, VK_LCONTROL, VK_LSHIFT, VK_RCONTROL, VK_RSHIFT, VK_S, VK_SPACE,
    VK_W,
};
use pengvin_mod::overlay::Overlay;
use pengvin_mod::{Host, LogLevel, NativeMod, declare_mod};

use state::{
    ACTIVE, CAM_HANDLE, FOCUS_APPLIED, FOCUS_STREAMING, GUARD_SWITCHES, LOOK_SENSITIVITY,
    MOVE_SPEED, MOUSE_DX, MOUSE_DY, MOUSE_WHEEL, PAD_LT, PAD_LX, PAD_LY, PAD_RT, PAD_RX, PAD_RY,
    POSE, REFERENCE, SCRIPT_CAMERA, SHOW_HUD, SHUTDOWN, TOGGLE, VEL_X, VEL_Y, VEL_Z,
    VIEW_OVERRIDE, VIEW_SKIPS, VIEW_WRITES, f32_load, f32_store,
};

const TOGGLE_KEY: u8 = VK_F8;
const TOGGLE_PAD: u32 = PAD_LEFT_SHOULDER | PAD_RIGHT_THUMB;
const WORLD_LIMIT: f32 = 1_000_000.0;
const PITCH_LIMIT: f32 = 1.553_343; // 89 degrees
const MOUSE_RADIANS_PER_PIXEL: f32 = 0.0022;
const PAD_LOOK_RATE: f32 = 2.4; // radians per second at full right stick
const PAD_PITCH_RATE: f32 = 1.7;
const SPEED_TAU: f32 = 0.06; // velocity smoothing time constant
const REATTACH_FRAMES: u32 = 30;
const STICK_DEADZONE: f32 = 0.16;

/// One-off camera creation attempts while the script camera is enabled. A
/// failed creation never stops the final-view path from working.
static CAMERA_NEXT_TRY: AtomicU32 = AtomicU32::new(0);
static CAMERA_FAIL_LOGGED: AtomicBool = AtomicBool::new(false);
static CAMERA_APPLY_FAILED: AtomicBool = AtomicBool::new(false);
static CAMERA_STATE_WARNED: AtomicBool = AtomicBool::new(false);

struct ConfigIds {
    move_speed: ConfigId,
    look_sensitivity: ConfigId,
    script_camera: ConfigId,
    guard_switches: ConfigId,
    view_override: ConfigId,
    focus_streaming: ConfigId,
    show_hud: ConfigId,
}

struct UnboundView {
    host: Host,
    settings: OnceLock<ConfigIds>,
}

impl UnboundView {
    fn refresh_settings(&self) {
        let Some(ids) = self.settings.get() else {
            return;
        };
        let config = self.host.config();
        let speed = config.get_float(ids.move_speed) as f32;
        if speed.is_finite() {
            f32_store(&MOVE_SPEED, speed.clamp(0.5, 100.0));
        }
        let sensitivity = config.get_float(ids.look_sensitivity) as f32;
        if sensitivity.is_finite() {
            f32_store(&LOOK_SENSITIVITY, sensitivity.clamp(0.05, 5.0));
        }
        SCRIPT_CAMERA.store(config.get_bool(ids.script_camera), Ordering::Relaxed);
        GUARD_SWITCHES.store(config.get_bool(ids.guard_switches), Ordering::Relaxed);
        VIEW_OVERRIDE.store(config.get_bool(ids.view_override), Ordering::Relaxed);
        FOCUS_STREAMING.store(config.get_bool(ids.focus_streaming), Ordering::Relaxed);
        SHOW_HUD.store(config.get_bool(ids.show_hud), Ordering::Relaxed);
    }

    fn start(&self, frame: u32) {
        let Some(initial) = camera::current_pose(&self.host) else {
            self.host.log(
                LogLevel::Warn,
                "unboundview-vi: no rendered or gameplay camera yet; try again after the 3D scene is up",
            );
            self.host.toast("UnboundView VI: no camera yet", 1400);
            return;
        };
        if !self.host.input().focus(true) {
            self.host.log(
                LogLevel::Warn,
                "unboundview-vi: another mod owns the input focus; UnboundView VI not started",
            );
            self.host.toast("UnboundView VI: another mod has input focus", 1800);
            return;
        }

        let mut pose = initial;
        // The title camera's roll is kept only as the reference for matching the
        // final-view rows; the free camera itself flies upright.
        pose.roll = 0.0;
        POSE.store(pose);
        REFERENCE.store(initial);
        reset_input();

        let handle = if SCRIPT_CAMERA.load(Ordering::Relaxed) {
            self.try_create_camera(frame, &pose)
        } else {
            0
        };
        if handle != 0 {
            CAM_HANDLE.store(handle, Ordering::Release);
            if !camera::apply(&self.host, handle, &pose) {
                self.host.log(
                    LogLevel::Warn,
                    "unboundview-vi: the script camera was created but its pose could not be applied",
                );
            }
        }
        CAMERA_STATE_WARNED.store(false, Ordering::Release);
        ACTIVE.store(true, Ordering::Release);
        self.host.input().set_cursor_visible(false);
        set_cursor_hidden(&self.host, true);
        self.host.input().block_title(BLOCK_KEYBOARD | BLOCK_MOUSE | BLOCK_ALL_PAD);
        let mode = if handle != 0 { "script camera + final view" } else { "final view only" };
        self.host.log(
            LogLevel::Info,
            &format!(
                "unboundview-vi: on at ({:.1}, {:.1}, {:.1}) heading {:.1} deg pitch {:.1} deg fov {:.0} ({mode})",
                pose.at[0],
                pose.at[1],
                pose.at[2],
                pose.heading.to_degrees(),
                pose.pitch.to_degrees(),
                pose.fov
            ),
        );
        self.host.toast("UnboundView VI on", 1200);
    }

    fn stop(&self) {
        let was_active = ACTIVE.swap(false, Ordering::AcqRel);
        // ACTIVE is already false, so the watchers no longer guard the script
        // camera's release calls below.
        let handle = CAM_HANDLE.swap(0, Ordering::AcqRel);
        if handle != 0 {
            camera::release(&self.host, handle);
        }
        camera::clear_focus(&self.host);
        let _ = self.host.input().focus(false);
        self.host.input().set_cursor_visible(false);
        set_cursor_hidden(&self.host, false);
        reset_input();
        CAMERA_STATE_WARNED.store(false, Ordering::Release);
        if was_active {
            self.host.log(
                LogLevel::Info,
                &format!(
                    "unboundview-vi: off (final-view rewrites {}, skipped {})",
                    VIEW_WRITES.load(Ordering::Relaxed),
                    VIEW_SKIPS.load(Ordering::Relaxed)
                ),
            );
            self.host.toast("UnboundView VI off", 1200);
        }
    }

    fn try_create_camera(&self, frame: u32, pose: &state::Pose) -> u32 {
        CAMERA_NEXT_TRY.store(frame.saturating_add(REATTACH_FRAMES), Ordering::Release);
        match camera::create(&self.host) {
            Some(handle) => {
                CAMERA_FAIL_LOGGED.store(false, Ordering::Release);
                self.host.log(
                    LogLevel::Info,
                    &format!(
                        "unboundview-vi: script camera {handle} created (fov {:.0})",
                        pose.fov
                    ),
                );
                handle
            }
            None => {
                if !CAMERA_FAIL_LOGGED.swap(true, Ordering::AcqRel) {
                    self.host.log(
                        LogLevel::Warn,
                        "unboundview-vi: script camera creation failed; the final-view override keeps working and creation will be retried",
                    );
                }
                0
            }
        }
    }

    /// Keeps the script camera (when enabled) created, posed, active and
    /// rendering. Watches prevent game scripts from switching it away; this
    /// catches engine-side switches and re-creates a camera the title destroyed.
    fn drive_script_camera(&self, frame: u32, pose: &state::Pose) {
        if !SCRIPT_CAMERA.load(Ordering::Relaxed) {
            let handle = CAM_HANDLE.swap(0, Ordering::AcqRel);
            if handle != 0 {
                camera::release(&self.host, handle);
                CAMERA_APPLY_FAILED.store(false, Ordering::Release);
                self.host.log(LogLevel::Info, "unboundview-vi: script camera off; using final view only");
            }
            return;
        }

        let mut handle = CAM_HANDLE.load(Ordering::Acquire);
        if handle != 0 && !camera::exists(&self.host, handle) {
            CAM_HANDLE.store(0, Ordering::Release);
            self.host.log(
                LogLevel::Info,
                &format!("unboundview-vi: the title destroyed script camera {handle}; re-creating"),
            );
            handle = 0;
        }
        if handle == 0 {
            if frame >= CAMERA_NEXT_TRY.load(Ordering::Acquire) {
                handle = self.try_create_camera(frame, pose);
                if handle != 0 {
                    CAM_HANDLE.store(handle, Ordering::Release);
                }
            }
            if handle == 0 {
                return;
            }
        }

        if !camera::apply(&self.host, handle, pose) {
            if !CAMERA_APPLY_FAILED.swap(true, Ordering::AcqRel) {
                self.host.log(
                    LogLevel::Warn,
                    "unboundview-vi: a script-camera call failed; re-asserting every tick",
                );
            }
        } else {
            if CAMERA_APPLY_FAILED.swap(false, Ordering::AcqRel) {
                self.host.log(LogLevel::Info, "unboundview-vi: script-camera calls recover");
            }
            // Two seconds apart: notice if the title keeps deactivating our camera
            // without going through a watched script native. The final-view path
            // still renders the free camera in that case.
            if frame % 120 == 0 {
                let (active, rendering) = camera::state(&self.host, handle);
                if !active || !rendering {
                    if !CAMERA_STATE_WARNED.swap(true, Ordering::AcqRel) {
                        self.host.log(
                            LogLevel::Warn,
                            &format!(
                                "unboundview-vi: script camera {handle} is not active/rendering ({active}/{rendering}); the final-view override keeps the view free"
                            ),
                        );
                    }
                } else if CAMERA_STATE_WARNED.swap(false, Ordering::AcqRel) {
                    self.host.log(
                        LogLevel::Info,
                        &format!("unboundview-vi: script camera {handle} is active and rendering again"),
                    );
                }
            }
        }
    }

    fn step(&self, dt: f32) -> (state::Pose, [f32; 3]) {
        let mut pose = POSE.load();
        let input = self.host.input();
        let focused = input.window_focused();

        // Always drain edge input, even when unfocused, so a click or stick
        // pushed in another window cannot act later.
        let dx = MOUSE_DX.swap(0, Ordering::AcqRel);
        let dy = MOUSE_DY.swap(0, Ordering::AcqRel);
        let wheel = MOUSE_WHEEL.swap(0, Ordering::AcqRel);
        let pad_lx = consume_f32(&PAD_LX);
        let pad_ly = consume_f32(&PAD_LY);
        let pad_rx = consume_f32(&PAD_RX);
        let pad_ry = consume_f32(&PAD_RY);
        let pad_lt = consume_f32(&PAD_LT);
        let pad_rt = consume_f32(&PAD_RT);
        let (dx, dy, wheel, pad_lx, pad_ly, pad_rx, pad_ry, pad_lt, pad_rt) = if focused {
            (dx, dy, wheel, pad_lx, pad_ly, pad_rx, pad_ry, pad_lt, pad_rt)
        } else {
            (0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
        };

        let sensitivity = f32_load(&LOOK_SENSITIVITY).clamp(0.05, 5.0);
        if focused {
            let mouse = MOUSE_RADIANS_PER_PIXEL * sensitivity;
            pose.heading -= dx as f32 * mouse;
            pose.pitch -= dy as f32 * mouse;
            if wheel != 0 {
                pose.fov = (pose.fov - wheel as f32 * 2.5).clamp(camera::MIN_FOV, camera::MAX_FOV);
            }
            pose.heading -= pad_rx * PAD_LOOK_RATE * sensitivity * dt;
            pose.pitch += pad_ry * PAD_PITCH_RATE * sensitivity * dt;
        }
        pose.pitch = pose.pitch.clamp(-PITCH_LIMIT, PITCH_LIMIT);
        pose.heading = (pose.heading + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;

        let (right, forward) = camera::move_axes(pose.heading, pose.pitch);
        let key = |vk: u8| focused && input.is_key_down(vk);
        let keyboard_forward = if key(VK_W) { 1.0 } else { 0.0 } - if key(VK_S) { 1.0 } else { 0.0 };
        let keyboard_right = if key(VK_D) { 1.0 } else { 0.0 } - if key(VK_A) { 1.0 } else { 0.0 };
        let keyboard_up = if key(VK_SPACE) { 1.0 } else { 0.0 }
            - if key(VK_LCONTROL) || key(VK_RCONTROL) { 1.0 } else { 0.0 };
        let boost = if key(VK_LSHIFT) || key(VK_RSHIFT) { 3.0 } else { 1.0 };

        let forward_input = keyboard_forward + pad_ly;
        let right_input = keyboard_right + pad_lx;
        let up_input = keyboard_up + pad_rt - pad_lt;
        let mut move_input = [0.0f32; 3];
        for i in 0..3 {
            move_input[i] = forward[i] * forward_input + right[i] * right_input;
        }
        move_input[2] += up_input;
        let length = (move_input[0] * move_input[0]
            + move_input[1] * move_input[1]
            + move_input[2] * move_input[2])
            .sqrt();
        if length > 1.0 {
            for value in &mut move_input {
                *value /= length;
            }
        }
        let speed = f32_load(&MOVE_SPEED).clamp(0.5, 100.0) * boost;
        let desired = [move_input[0] * speed, move_input[1] * speed, move_input[2] * speed];

        let old = [f32_load(&VEL_X), f32_load(&VEL_Y), f32_load(&VEL_Z)];
        let alpha = if dt > 0.0 { 1.0 - (-dt / SPEED_TAU).exp() } else { 0.0 };
        let mut velocity = [0.0f32; 3];
        for i in 0..3 {
            velocity[i] = old[i] + (desired[i] - old[i]) * alpha;
            if !velocity[i].is_finite() {
                velocity[i] = 0.0;
            }
        }
        let mut at = pose.at;
        if dt > 0.0 {
            at[0] += velocity[0] * dt;
            at[1] += velocity[1] * dt;
            at[2] += velocity[2] * dt;
        }
        if at.iter().all(|v| v.is_finite()) {
            for i in 0..3 {
                if at[i].abs() > WORLD_LIMIT {
                    at[i] = at[i].clamp(-WORLD_LIMIT, WORLD_LIMIT);
                    velocity[i] = 0.0;
                }
            }
            pose.at = at;
        } else {
            velocity = [0.0; 3];
        }
        f32_store(&VEL_X, velocity[0]);
        f32_store(&VEL_Y, velocity[1]);
        f32_store(&VEL_Z, velocity[2]);
        (pose, velocity)
    }

    fn draw_hud(&self, surface: &Overlay) {
        if !ACTIVE.load(Ordering::Acquire) || !SHOW_HUD.load(Ordering::Relaxed) {
            return;
        }
        let scale = (surface.height / 1080.0).clamp(0.65, 2.5);
        let title_scale = 0.95 * scale;
        let text_scale = 0.67 * scale;
        let pose = POSE.load();
        let mode = if CAM_HANDLE.load(Ordering::Acquire) != 0 {
            "SCRIPT CAMERA"
        } else {
            "FINAL VIEW"
        };
        let line1 = format!(
            "{mode}   FOV {:.0}   {:.0}, {:.0}, {:.0}",
            pose.fov, pose.at[0], pose.at[1], pose.at[2]
        );
        let line2 = "WASD move   Space/Ctrl up/down   Shift boost   Wheel FOV   Toggle/Esc exit";
        let (title_w, title_h) = surface.measure("UNBOUNDVIEW VI", title_scale);
        let (line1_w, line1_h) = surface.measure(&line1, text_scale);
        let (line2_w, line2_h) = surface.measure(line2, text_scale);
        let pad_x = 12.0 * scale;
        let pad_y = 9.0 * scale;
        let gap = 6.0 * scale;
        let width = title_w.max(line1_w).max(line2_w) + pad_x * 2.0;
        let height = pad_y * 2.0 + title_h + line1_h + line2_h + gap * 2.0;
        let x = 20.0 * scale;
        let y = 20.0 * scale;
        surface.rect(x, y, width, height, [0.015, 0.055, 0.07, 0.84], 7.0 * scale);
        surface.outline(
            x,
            y,
            width,
            height,
            [0.30, 0.90, 0.86, 0.75],
            7.0 * scale,
            1.25 * scale,
        );
        surface.text(x + pad_x, y + pad_y, "UNBOUNDVIEW VI", title_scale, [0.58, 0.98, 0.92, 1.0], 0);
        surface.text(
            x + pad_x,
            y + pad_y + title_h + gap,
            &line1,
            text_scale,
            [0.93, 0.99, 0.97, 1.0],
            0,
        );
        surface.text(
            x + pad_x,
            y + pad_y + title_h + gap + line1_h + gap,
            line2,
            text_scale,
            [0.58, 0.72, 0.73, 1.0],
            0,
        );

        // A small reticle marks the free camera's optical centre.
        surface.circle(
            surface.width * 0.5,
            surface.height * 0.5,
            1.9 * scale,
            [1.0, 1.0, 1.0, 0.8],
            0.0,
        );
    }
}

/// Hides the OS pointer through the ABI v1.6 window table while the free
/// camera owns the mouse. The host clears this automatically when the mod closes.
fn set_cursor_hidden(host: &Host, hidden: bool) {
    let window = host.raw().window;
    // SAFETY: the host pins this table for the mod's lifetime and the call is
    // valid from any thread.
    unsafe { (window.set_cursor_hidden)(window.ctx, hidden) };
}

fn consume_f32(value: &AtomicU32) -> f32 {
    f32::from_bits(value.swap(0, Ordering::AcqRel))
}

fn reset_input() {
    MOUSE_DX.swap(0, Ordering::AcqRel);
    MOUSE_DY.swap(0, Ordering::AcqRel);
    MOUSE_WHEEL.swap(0, Ordering::AcqRel);
    PAD_LX.swap(0, Ordering::AcqRel);
    PAD_LY.swap(0, Ordering::AcqRel);
    PAD_RX.swap(0, Ordering::AcqRel);
    PAD_RY.swap(0, Ordering::AcqRel);
    PAD_LT.swap(0, Ordering::AcqRel);
    PAD_RT.swap(0, Ordering::AcqRel);
    f32_store(&VEL_X, 0.0);
    f32_store(&VEL_Y, 0.0);
    f32_store(&VEL_Z, 0.0);
}

fn deadzone(value: f32) -> f32 {
    if !value.is_finite() || value.abs() < STICK_DEADZONE {
        0.0
    } else {
        let sign = value.signum();
        (value.abs() - STICK_DEADZONE) / (1.0 - STICK_DEADZONE) * sign
    }
}

unsafe extern "C" fn on_toggle(_user: usize, _id: ActionId) {
    if !SHUTDOWN.load(Ordering::Acquire) {
        TOGGLE.store(true, Ordering::Release);
    }
}

impl NativeMod for UnboundView {
    const HAS_OVERLAY: bool = true;
    const HAS_KEY_LISTENER: bool = true;
    const HAS_MOUSE_LISTENER: bool = true;
    const HAS_GAMEPAD_LISTENER: bool = true;

    fn init(host: Host) -> Result<Self, String> {
        SHUTDOWN.store(false, Ordering::Release);
        host.log(LogLevel::Info, "unboundview-vi: loading");
        Ok(Self { host, settings: OnceLock::new() })
    }

    fn register(&self, host: Host) -> Result<(), String> {
        let config = host.config();
        let settings = ConfigIds {
            move_speed: config
                .register_float(
                    "move_speed",
                    "Move speed",
                    "Camera speed in metres per second (Shift boosts it 3x).",
                    8.0,
                    0.5,
                    100.0,
                    0.5,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register move_speed".to_owned())?,
            look_sensitivity: config
                .register_float(
                    "look_sensitivity",
                    "Look sensitivity",
                    "Mouse and right-stick look multiplier.",
                    1.0,
                    0.05,
                    5.0,
                    0.05,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register look_sensitivity".to_owned())?,
            script_camera: config
                .register_bool(
                    "script_camera",
                    "Script camera",
                    "Create and drive a native script camera. Gives camera FOV control and correct streaming/culling. Turn off to use only the final-view override.",
                    true,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register script_camera".to_owned())?,
            guard_switches: config
                .register_bool(
                    "guard_switches",
                    "Block camera switches",
                    "Ignore game script calls that would deactivate or stop the script camera (SET_CAM_ACTIVE, RENDER_SCRIPT_CAMS and friends).",
                    true,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register guard_switches".to_owned())?,
            view_override: config
                .register_bool(
                    "view_override",
                    "Force final view",
                    "Rewrite the title's final 3D view transform. This keeps cutscenes, photo mode and engine-side camera changes on the UnboundView VI camera.",
                    true,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register view_override".to_owned())?,
            focus_streaming: config
                .register_bool(
                    "focus_streaming",
                    "Stream around camera",
                    "Tell the title to stream, cull and reflect around the camera instead of the player.",
                    true,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register focus_streaming".to_owned())?,
            show_hud: config
                .register_bool(
                    "show_hud",
                    "Show HUD",
                    "Draw the UnboundView VI badge and reticle.",
                    true,
                    None,
                    0,
                )
                .ok_or_else(|| "failed to register show_hud".to_owned())?,
        };
        self.settings
            .set(settings)
            .map_err(|_| "UnboundView VI settings were already registered".to_owned())?;

        host.actions()
            .action("toggle", "Toggle UnboundView VI")
            .description("Detaches the camera from the player. Press again or Escape to return.")
            .default_key(KeyChord::key(TOGGLE_KEY))
            .default_pad(PadChord::new(TOGGLE_PAD))
            .consume(true)
            .on_trigger(on_toggle, 0)
            .ok_or_else(|| "failed to register the toggle action".to_owned())?;

        let _ = camera::install(&host);
        host.log(
            LogLevel::Info,
            "unboundview-vi: F8 toggles. In the camera: WASD, Space/Ctrl, Shift, mouse, wheel; Esc exits.",
        );
        Ok(())
    }

    fn tick(&self, frame: u32, dt: f64, _player_ready: bool) {
        if SHUTDOWN.load(Ordering::Acquire) {
            return;
        }
        self.refresh_settings();
        if TOGGLE.swap(false, Ordering::AcqRel) {
            if ACTIVE.load(Ordering::Acquire) {
                self.stop();
            } else {
                self.start(frame);
            }
        }
        if !ACTIVE.load(Ordering::Acquire) {
            if FOCUS_APPLIED.load(Ordering::Acquire) {
                camera::clear_focus(&self.host);
            }
            return;
        }

        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) as f32 } else { 0.0 };
        self.host.input().block_title(BLOCK_KEYBOARD | BLOCK_MOUSE | BLOCK_ALL_PAD);
        let (pose, velocity) = self.step(dt);
        POSE.store(pose);
        self.drive_script_camera(frame, &pose);
        camera::refresh_reference(&self.host);
        if FOCUS_STREAMING.load(Ordering::Relaxed) {
            if camera::focus_ready() {
                camera::apply_focus(&self.host, pose.at, velocity);
            }
        } else {
            camera::clear_focus(&self.host);
        }
    }

    fn on_key(&self, vk: u8, down: bool, repeats: u16, _modifiers: u8) -> bool {
        if !ACTIVE.load(Ordering::Acquire) {
            return false;
        }
        if down && repeats == 0 && vk == VK_ESCAPE {
            TOGGLE.store(true, Ordering::Release);
        }
        true
    }

    fn on_mouse(&self, _buttons: u8, dx: i32, dy: i32, wheel: i32) -> bool {
        if !ACTIVE.load(Ordering::Acquire) {
            return false;
        }
        if self.host.input().window_focused() {
            if dx != 0 {
                MOUSE_DX.fetch_add(dx, Ordering::Relaxed);
            }
            if dy != 0 {
                MOUSE_DY.fetch_add(dy, Ordering::Relaxed);
            }
            if wheel != 0 {
                MOUSE_WHEEL.fetch_add(wheel, Ordering::Relaxed);
            }
        }
        true
    }

    fn on_gamepad(&self, _slot: u32, connected: bool, pad: &mut Pad) -> u32 {
        if !ACTIVE.load(Ordering::Acquire) {
            return 0;
        }
        let focused = self.host.input().window_focused();
        if connected && focused {
            f32_store(&PAD_LX, deadzone(pad.left_x));
            f32_store(&PAD_LY, deadzone(pad.left_y));
            f32_store(&PAD_RX, deadzone(pad.right_x));
            f32_store(&PAD_RY, deadzone(pad.right_y));
            f32_store(&PAD_LT, pad.left_trigger.clamp(0.0, 1.0));
            f32_store(&PAD_RT, pad.right_trigger.clamp(0.0, 1.0));
        } else {
            for value in [&PAD_LX, &PAD_LY, &PAD_RX, &PAD_RY, &PAD_LT, &PAD_RT] {
                f32_store(value, 0.0);
            }
        }
        u32::MAX
    }

    fn overlay(&self, surface: &Overlay) {
        self.draw_hud(surface);
    }

    fn shutdown(&self) {
        SHUTDOWN.store(true, Ordering::Release);
        ACTIVE.store(false, Ordering::Release);
        let _ = self.host.input().focus(false);
        self.host.input().set_cursor_visible(false);
        set_cursor_hidden(&self.host, false);
        camera::unwatch(&self.host);
        self.host.log(
            LogLevel::Info,
            &format!(
                "unboundview-vi: shutdown (final-view rewrites {}, skipped {})",
                VIEW_WRITES.load(Ordering::Relaxed),
                VIEW_SKIPS.load(Ordering::Relaxed)
            ),
        );
    }
}

declare_mod!(UnboundView);
