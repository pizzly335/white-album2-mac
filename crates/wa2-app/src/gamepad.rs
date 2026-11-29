//! Game controller input (DualSense / DualShock 4 / any macOS extended gamepad) via the native
//! GameController framework (`mac_gamepad.m`). Polled once per frame; turns raw button state into
//! press events with key-repeat for directions and L1/R1, mirroring the PS3 edition's controls.

use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Default)]
struct RawPadState {
    buttons: u32,
    lx: f32,
    ly: f32,
    connected: i32,
}

extern "C" {
    fn wa2_pad_poll(out: *mut RawPadState);
}

/// Buttons by PlayStation name; bit order matches `mac_gamepad.m`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadButton {
    Cross,
    Circle,
    Square,
    Triangle,
    L1,
    R1,
    L2,
    R2,
    Up,
    Down,
    Left,
    Right,
    Start,
    Select,
    L3,
    R3,
}

const ALL_BUTTONS: [PadButton; 16] = [
    PadButton::Cross,
    PadButton::Circle,
    PadButton::Square,
    PadButton::Triangle,
    PadButton::L1,
    PadButton::R1,
    PadButton::L2,
    PadButton::R2,
    PadButton::Up,
    PadButton::Down,
    PadButton::Left,
    PadButton::Right,
    PadButton::Start,
    PadButton::Select,
    PadButton::L3,
    PadButton::R3,
];

const STICK_THRESHOLD: f32 = 0.5;
const REPEAT_DELAY: Duration = Duration::from_millis(350);
const REPEAT_INTERVAL: Duration = Duration::from_millis(90);

impl PadButton {
    const fn bit(self) -> u32 {
        1 << self as u32
    }

    const fn repeats(self) -> bool {
        matches!(
            self,
            Self::Up | Self::Down | Self::Left | Self::Right | Self::L1 | Self::R1
        )
    }
}

/// One frame of controller input.
#[derive(Debug, Default)]
pub struct PadFrame {
    /// Buttons that went down this frame, plus auto-repeats of held directions / L1 / R1.
    pub pressed: Vec<PadButton>,
    /// `Some(held)` when the Square (skip) hold state changed this frame.
    pub square_changed: Option<bool>,
}

#[derive(Default)]
pub struct Gamepad {
    prev: u32,
    next_repeat: [Option<Instant>; 16],
    connected: bool,
}

impl Gamepad {
    /// Forget held buttons (window lost focus). Returns whether Square (skip) was being held.
    pub fn reset(&mut self) -> bool {
        let square_was_held = self.prev & PadButton::Square.bit() != 0;
        self.prev = 0;
        self.next_repeat = [None; 16];
        square_was_held
    }

    pub fn poll(&mut self, now: Instant) -> PadFrame {
        let mut raw = RawPadState::default();
        // SAFETY: `wa2_pad_poll` only writes one `RawPadState` through the pointer we own.
        unsafe { wa2_pad_poll(&mut raw) };
        let connected = raw.connected != 0;
        if connected != self.connected {
            self.connected = connected;
            log::info!(
                "Game controller {}",
                if connected {
                    "connected"
                } else {
                    "disconnected"
                }
            );
        }

        // The left stick doubles as the D-pad.
        let mut cur = raw.buttons;
        if raw.ly > STICK_THRESHOLD {
            cur |= PadButton::Up.bit();
        } else if raw.ly < -STICK_THRESHOLD {
            cur |= PadButton::Down.bit();
        }
        if raw.lx > STICK_THRESHOLD {
            cur |= PadButton::Right.bit();
        } else if raw.lx < -STICK_THRESHOLD {
            cur |= PadButton::Left.bit();
        }

        let mut frame = PadFrame::default();
        for (i, b) in ALL_BUTTONS.into_iter().enumerate() {
            let (is_down, was_down) = (cur & b.bit() != 0, self.prev & b.bit() != 0);
            if is_down && !was_down {
                frame.pressed.push(b);
                self.next_repeat[i] = b.repeats().then(|| now + REPEAT_DELAY);
            } else if is_down {
                if let Some(t) = self.next_repeat[i].filter(|t| now >= *t) {
                    frame.pressed.push(b);
                    self.next_repeat[i] = Some(t.max(now - REPEAT_INTERVAL) + REPEAT_INTERVAL);
                }
            } else {
                self.next_repeat[i] = None;
            }
            if b == PadButton::Square && is_down != was_down {
                frame.square_changed = Some(is_down);
            }
        }
        self.prev = cur;
        frame
    }
}
