//! In-process SDL rumble routing. Keep the host timing and do not open another
//! gamepad handle. Only change the selected device. The ASI invokes the original
//! trigger writer directly while its short trigger lease is active.
use crate::{
    config::Config,
    logger,
    sdl::{Rumble, Sdl},
};
use minhook::MinHook;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicU32, AtomicU64, Ordering::*},
        OnceLock,
    },
};

type Pad = *mut c_void;
static ID: OnceLock<unsafe extern "C" fn(Pad) -> u32> = OnceLock::new();
static BODY: OnceLock<Rumble> = OnceLock::new();
static TRIGGER: OnceLock<Rumble> = OnceLock::new();
static GRIP_PAD: AtomicU32 = AtomicU32::new(0);
static LEVELS: AtomicU64 = AtomicU64::new(0xffff_ffff_ffff);
static OWNER: AtomicU32 = AtomicU32::new(0);

pub fn select_grips(id: Option<u32>, cfg: &Config) {
    let [l, r, cap] = [cfg.grip_left, cfg.grip_right, cfg.grip_limit]
        .map(|v| (v.clamp(0., 1.) * 65535.).round() as u64);
    LEVELS.store(l | (r << 16) | (cap << 32), Release);
    GRIP_PAD.store(if cfg.enabled { id.unwrap_or(0) } else { 0 }, Release);
}

pub fn take_triggers(id: Option<u32>) {
    OWNER.store(id.unwrap_or(0), Release);
}

fn scale(v: u16, factor: u16, cap: u16) -> u16 {
    (((u32::from(v) * u32::from(factor) + 32767) / 65535) as u16).min(cap)
}

unsafe extern "C" fn grip(pad: Pad, mut left: u16, mut right: u16, ms: u32) -> bool {
    let Some(send) = BODY.get() else { return false };
    let id = GRIP_PAD.load(Acquire);
    let levels = LEVELS.load(Acquire);
    if id == 0
        || levels == 0xffff_ffff_ffff
        || pad.is_null()
        || ID.get().is_none_or(|get| get(pad) != id)
    {
        return send(pad, left, right, ms);
    }
    let cap = (levels >> 32) as u16;
    left = scale(left, levels as u16, cap);
    right = scale(right, (levels >> 16) as u16, cap);
    let stopped = left == 0 && right == 0;
    let sent = send(pad, left, right, if stopped { 0 } else { ms.min(2000) });
    sent || (stopped && send(pad, 0, 0, 0))
}

unsafe extern "C" fn trigger(pad: Pad, left: u16, right: u16, ms: u32) -> bool {
    let id = OWNER.load(Acquire);
    if id != 0 && !pad.is_null() && ID.get().is_some_and(|get| get(pad) == id) {
        return true;
    }
    TRIGGER.get().is_some_and(|send| send(pad, left, right, ms))
}

fn install(target: Rumble, filter: Rumble, slot: &'static OnceLock<Rumble>) -> Option<Rumble> {
    let target = target as *mut c_void;
    // Both functions use SDL's exact (gamepad, u16, u16, u32) ABI.
    unsafe {
        if let Some(writer) = slot.get() {
            MinHook::enable_hook(target).ok()?;
            return Some(*writer);
        }
        let original = MinHook::create_hook(target, filter as *mut c_void).ok()?;
        let writer = std::mem::transmute::<*mut c_void, Rumble>(original);
        slot.set(writer).ok()?;
        MinHook::enable_hook(target).ok()?;
        Some(writer)
    }
}

#[derive(Default)]
pub struct Routing {
    pub grips: bool,
    pub triggers: bool,
}

impl Routing {
    pub fn enable(&mut self, api: &mut Sdl, need_grips: bool) {
        let _ = ID.set(api.pad_id);
        if need_grips && !self.grips {
            self.grips = install(api.grips, grip, &BODY).is_some();
            if !self.grips {
                logger::warn("Grip filter unavailable, using native rumble");
            } else {
                logger::always("SDL3 grip filter ready");
            }
        }
        if !self.triggers {
            if let Some(send) = install(api.rumble, trigger, &TRIGGER) {
                api.rumble = send;
                self.triggers = true;
                logger::always("SDL3 trigger arbitration ready");
            } else {
                logger::warn("SDL3 trigger arbitration unavailable");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_gain_and_peak_limit() {
        for value in [0, 1, 3000, 32768, 60000, 65535] {
            assert_eq!(scale(value, 65535, 65535), value);
            assert_eq!(scale(value, 0, 65535), 0);
            assert_eq!(scale(value, 65535, 23000), value.min(23000));
        }
        assert_eq!(scale(60000, 32768, 40000), 30000);
    }
}
