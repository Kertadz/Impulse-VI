use std::ffi::{c_void, CStr};
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{
    ReadProcessMemory, IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_NT_HEADERS64,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS,
    PAGE_PROTECTION_FLAGS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
};
use windows::Win32::System::SystemServices::{
    IMAGE_DOS_HEADER, IMAGE_IMPORT_BY_NAME, IMAGE_IMPORT_DESCRIPTOR,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::Input::XboxController::XINPUT_VIBRATION;

use crate::effects::{decode_effect, TriggerEffect, TARGET_L2, TARGET_R2};
use crate::logger;

/// VODKA 0.9.1 PE metadata and `game_base` global RVA (`0x145033DE8` - `0x140000000`).
const VODKA_091_TIMESTAMP: u32 = 0x6B2B_3B97;
const VODKA_091_IMAGE_SIZE: usize = 0x050D_5000;
const VODKA_091_GAME_BASE_RVA: usize = 0x0503_3DE8;

/// Expected build `1.0.2.1` (`game_scarlett_master.exe`) metadata observed in `vise.log` and `vodka.exe`.
const GAME_IMAGE_SIZE: usize = 0x0B06_C200;
const GAME_COFF_TIMESTAMP: u32 = 0x6AF7_83D4;

/// RVA of the DualSense/pad effect apply function pointer slot in `game_scarlett_master.exe`.
const PAD_APPLY_SLOT_RVA: usize = 0x065F_1CF0;
/// Original function RVA stored in `[PAD_APPLY_SLOT_RVA]` before VODKA hooks it.
const PAD_APPLY_ORIG_RVA: usize = 0x00C1_6250;

/// RVA and 17-byte prologue of `Pad::Apply` verified by VODKA (`0x1410953BE`).
const PAD_APPLY_FN_RVA: usize = 0x04E5_9960;
const PAD_APPLY_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xA0, 0x00, 0x00, 0x00, 0x48, 0x8B, 0xB1, 0xB0, 0x07,
    0x00, 0x00,
];

#[repr(C)]
struct EffectSpan {
    items: *const *const u8,
    count: u32,
}

type PadApplyFn = unsafe extern "system" fn(ctx: usize, span: *const EffectSpan);
type XInputSetStateFn = unsafe extern "system" fn(user_index: u32, vibration: *const XINPUT_VIBRATION) -> u32;
type ViceHookGetGameBaseFn = unsafe extern "C" fn() -> usize;

#[derive(Debug, Clone, Copy, Default)]
pub struct PadTriggerEffects {
    pub left: TriggerEffect,
    pub right: TriggerEffect,
    pub left_epoch: u64,
    pub right_epoch: u64,
    pub seq: u64,
}

static SHARED_EFFECTS: Mutex<PadTriggerEffects> = Mutex::new(PadTriggerEffects {
    left: TriggerEffect::Off,
    right: TriggerEffect::Off,
    left_epoch: 0,
    right_epoch: 0,
    seq: 0,
});
static WAKE_COND: Condvar = Condvar::new();
static WAKE_LOCK: Mutex<u64> = Mutex::new(0);

static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static PAD_SLOT_ADDR: AtomicUsize = AtomicUsize::new(0);
static PREV_PAD_APPLY: AtomicUsize = AtomicUsize::new(0);
static PAD_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

static XINPUT_IAT_SLOT: AtomicUsize = AtomicUsize::new(0);
static ORIG_XINPUT_SET_STATE: AtomicUsize = AtomicUsize::new(0);
static XINPUT_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

static BODY_LEFT_MOTOR: AtomicU16 = AtomicU16::new(0);
static BODY_RIGHT_MOTOR: AtomicU16 = AtomicU16::new(0);

static PAD_CALL_COUNT: AtomicU32 = AtomicU32::new(0);
static LOGGED_TRANSITIONS: AtomicU32 = AtomicU32::new(0);
static LOGGED_FIRST_SPAN: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_BODY: AtomicBool = AtomicBool::new(false);

unsafe fn safe_read<T: Copy>(addr: usize) -> Option<T> {
    if addr < 0x1_0000 {
        return None;
    }
    let mut out = std::mem::MaybeUninit::<T>::uninit();
    let mut bytes_read = 0usize;
    let ok = ReadProcessMemory(
        GetCurrentProcess(),
        addr as *const c_void,
        out.as_mut_ptr() as *mut c_void,
        size_of::<T>(),
        Some(&mut bytes_read),
    );
    if ok.is_ok() && bytes_read == size_of::<T>() {
        Some(out.assume_init())
    } else {
        None
    }
}

fn is_readable_protect(protect: PAGE_PROTECTION_FLAGS) -> bool {
    if (protect.0 & PAGE_NOACCESS.0) != 0 || (protect.0 & PAGE_GUARD.0) != 0 {
        return false;
    }
    let base = protect.0 & 0xFF;
    base == PAGE_READONLY.0
        || base == PAGE_READWRITE.0
        || base == PAGE_WRITECOPY.0
        || base == PAGE_EXECUTE_READ.0
        || base == PAGE_EXECUTE_READWRITE.0
        || base == PAGE_EXECUTE_WRITECOPY.0
}

pub fn wake_worker() {
    if let Ok(mut g) = WAKE_LOCK.lock() {
        *g = g.wrapping_add(1);
        WAKE_COND.notify_all();
    }
}

pub fn wait_for_event(timeout: std::time::Duration) {
    if let Ok(guard) = WAKE_LOCK.lock() {
        let _ = WAKE_COND.wait_timeout(guard, timeout);
    }
}

pub fn snapshot_effects() -> PadTriggerEffects {
    SHARED_EFFECTS
        .lock()
        .map(|g| *g)
        .unwrap_or_default()
}

pub fn snapshot_body_rumble() -> (f64, f64) {
    let l = f64::from(BODY_LEFT_MOTOR.load(Ordering::Relaxed)) / f64::from(u16::MAX);
    let r = f64::from(BODY_RIGHT_MOTOR.load(Ordering::Relaxed)) / f64::from(u16::MAX);
    (l, r)
}

unsafe fn is_valid_game_pe(base: usize) -> bool {
    let Some(dos) = safe_read::<IMAGE_DOS_HEADER>(base) else {
        return false;
    };
    if dos.e_magic != 0x5A4D {
        return false;
    }
    let e_lfanew = dos.e_lfanew as usize;
    if !(0x40..=0x1000).contains(&e_lfanew) {
        return false;
    }
    let Some(nt) = safe_read::<IMAGE_NT_HEADERS64>(base + e_lfanew) else {
        return false;
    };
    if nt.Signature != 0x0000_4550 {
        return false;
    }
    let img_size = nt.OptionalHeader.SizeOfImage as usize;
    let ts = nt.FileHeader.TimeDateStamp;
    img_size == GAME_IMAGE_SIZE && ts == GAME_COFF_TIMESTAMP
}

pub fn find_game_base() -> Option<usize> {
    unsafe {
        if let Ok(exe) = GetModuleHandleW(PCWSTR::null()) {
            let vodka_base = exe.0 as usize;
            if let Some(dos) = safe_read::<IMAGE_DOS_HEADER>(vodka_base) {
                if dos.e_magic == 0x5A4D && (0x40..=0x1000).contains(&(dos.e_lfanew as usize)) {
                    if let Some(nt) = safe_read::<IMAGE_NT_HEADERS64>(vodka_base + dos.e_lfanew as usize) {
                        if nt.Signature == 0x0000_4550
                            && nt.FileHeader.TimeDateStamp == VODKA_091_TIMESTAMP
                            && nt.OptionalHeader.SizeOfImage as usize == VODKA_091_IMAGE_SIZE
                        {
                            if let Some(base) = safe_read::<usize>(vodka_base + VODKA_091_GAME_BASE_RVA) {
                                if base >= 0x1_0000 && verify_pad_apply_build(base) {
                                    return Some(base);
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Ok(vh) = GetModuleHandleW(windows::core::w!("ViceHook.dll")) {
            if let Some(proc) = GetProcAddress(vh, windows::core::s!("getGameBase")) {
                let func: ViceHookGetGameBaseFn = std::mem::transmute(proc);
                let base = func();
                if is_valid_game_pe(base) {
                    return Some(base);
                }
            }
        }

        let mut addr: usize = 0x1_0000;
        let max_addr: usize = 0x7FFF_FFFF_0000;
        let mut mbi = MEMORY_BASIC_INFORMATION::default();

        while addr < max_addr {
            let ret = VirtualQuery(
                Some(addr as *const c_void),
                &mut mbi,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            if ret == 0 {
                break;
            }
            let region_base = mbi.BaseAddress as usize;
            let region_size = mbi.RegionSize;
            if mbi.State == MEM_COMMIT
                && region_size >= 0x1000
                && is_readable_protect(mbi.Protect)
            {
                let mut probe = (region_base + 0xFFFF) & !0xFFFFusize;
                if region_base & 0xFFFF == 0 {
                    probe = region_base;
                }
                let region_end = region_base.saturating_add(region_size);
                while probe.saturating_add(0x1000) <= region_end {
                    if safe_read::<u16>(probe) == Some(0x5A4D) && is_valid_game_pe(probe) {
                        return Some(probe);
                    }
                    probe = probe.saturating_add(0x1_0000);
                }
            }
            let next = region_base.saturating_add(region_size.max(0x1000));
            if next <= addr {
                break;
            }
            addr = next;
        }
    }
    None
}

pub fn is_vodka_pad_hook_ready(game_base: usize) -> bool {
    unsafe {
        let Some(current) = safe_read::<usize>(game_base + PAD_APPLY_SLOT_RVA) else {
            return false;
        };
        let orig = game_base + PAD_APPLY_ORIG_RVA;
        current != orig && current != 0
    }
}

pub fn verify_pad_apply_build(game_base: usize) -> bool {
    unsafe {
        let Some(bytes) = safe_read::<[u8; 17]>(game_base + PAD_APPLY_FN_RVA) else {
            return false;
        };
        if bytes == PAD_APPLY_PROLOGUE {
            return true;
        }
        // VODKA overwrites the first 14 bytes with `FF 25 00 00 00 00 <8-byte addr>` + 90 90 90.
        bytes[0] == 0xFF && bytes[1] == 0x25 && bytes[14..17] == [0x90, 0x90, 0x90]
    }
}

unsafe extern "system" fn detour_pad_apply(ctx: usize, span: *const EffectSpan) {
    let prev = PREV_PAD_APPLY.load(Ordering::Acquire);
    if prev != 0 {
        let prev_fn: PadApplyFn = std::mem::transmute(prev);
        prev_fn(ctx, span);
    }

    let call_num = PAD_CALL_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    let game_base = GAME_BASE.load(Ordering::Acquire);
    if game_base == 0 || span.is_null() {
        return;
    }

    let span_ref = &*span;
    if !LOGGED_FIRST_SPAN.swap(true, Ordering::Relaxed) {
        logger::info(&format!(
            "First PadEffect apply call #{call_num}: items={:?}, count={}",
            span_ref.items, span_ref.count
        ));
    }

    if span_ref.items.is_null() || span_ref.count == 0 || span_ref.count > 64 {
        return;
    }

    let items = std::slice::from_raw_parts(span_ref.items, span_ref.count as usize);
    let game_end = game_base.saturating_add(GAME_IMAGE_SIZE);

    let mut new_lt: Option<(TriggerEffect, u32, [u8; 11])> = None;
    let mut new_rt: Option<(TriggerEffect, u32, [u8; 11])> = None;

    for &effect_ptr in items {
        if effect_ptr.is_null() || (effect_ptr as usize) < 0x1_0000 {
            continue;
        }
        let vtable = *(effect_ptr as *const usize);
        if vtable < game_base || vtable.saturating_add(0x10) > game_end {
            continue;
        }
        let get_kind_addr = *((vtable + 8) as *const usize);
        if get_kind_addr < game_base || get_kind_addr >= game_end {
            continue;
        }
        let get_kind: unsafe extern "system" fn(*const u8) -> u32 =
            std::mem::transmute(get_kind_addr);
        let kind = get_kind(effect_ptr);
        let target = *(effect_ptr.add(8) as *const u32);
        let mut params = [0u8; 11];
        params.copy_from_slice(std::slice::from_raw_parts(effect_ptr.add(0x10), 11));

        if let Some(decoded) = decode_effect(kind, &params) {
            if target == TARGET_L2 {
                new_lt = Some((decoded, kind, params));
            } else if target == TARGET_R2 {
                new_rt = Some((decoded, kind, params));
            }
        }
    }

    if new_lt.is_some() || new_rt.is_some() {
        let mut logged_lt: Option<(u32, [u8; 11], TriggerEffect)> = None;
        let mut logged_rt: Option<(u32, [u8; 11], TriggerEffect)> = None;

        if let Ok(mut guard) = SHARED_EFFECTS.lock() {
            let mut changed = false;
            if let Some((lt, kind, params)) = new_lt {
                if guard.left != lt {
                    guard.left = lt;
                    guard.left_epoch = guard.left_epoch.wrapping_add(1);
                    changed = true;
                    logged_lt = Some((kind, params, lt));
                }
            }
            if let Some((rt, kind, params)) = new_rt {
                if guard.right != rt {
                    guard.right = rt;
                    guard.right_epoch = guard.right_epoch.wrapping_add(1);
                    changed = true;
                    logged_rt = Some((kind, params, rt));
                }
            }
            if changed {
                guard.seq = guard.seq.wrapping_add(1);
            }
        }

        if logged_lt.is_some() || logged_rt.is_some() {
            let n = LOGGED_TRANSITIONS.fetch_add(1, Ordering::Relaxed);
            if n < 80 {
                if let Some((kind, params, eff)) = logged_lt {
                    logger::info(&format!(
                        "L2 effect #{} (ctx=0x{ctx:X}, call=#{call_num}, cnt={}): kind={kind}, params={params:02X?} -> {eff:?}",
                        n + 1,
                        span_ref.count
                    ));
                }
                if let Some((kind, params, eff)) = logged_rt {
                    logger::info(&format!(
                        "R2 effect #{} (ctx=0x{ctx:X}, call=#{call_num}, cnt={}): kind={kind}, params={params:02X?} -> {eff:?}",
                        n + 1,
                        span_ref.count
                    ));
                }
            }
        }
        wake_worker();
    }
}

pub fn install_pad_apply_hook(game_base: usize) -> Result<(), String> {
    if PAD_HOOK_INSTALLED.load(Ordering::Acquire) {
        return Ok(());
    }
    if !verify_pad_apply_build(game_base) {
        return Err("game_scarlett_master.exe Pad::Apply prologue mismatch".to_string());
    }

    unsafe {
        let slot_addr = game_base + PAD_APPLY_SLOT_RVA;
        let slot_ptr = slot_addr as *mut usize;
        let current = slot_ptr.read_volatile();
        if current == 0 {
            return Err("Pad effect apply slot is null".to_string());
        }

        let mut old_prot = PAGE_PROTECTION_FLAGS::default();
        VirtualProtect(
            slot_ptr as *const c_void,
            size_of::<usize>(),
            PAGE_READWRITE,
            &mut old_prot,
        )
        .map_err(|e| format!("VirtualProtect(RW) on pad slot failed: {e}"))?;

        GAME_BASE.store(game_base, Ordering::Release);
        PAD_SLOT_ADDR.store(slot_addr, Ordering::Release);
        PREV_PAD_APPLY.store(current, Ordering::Release);
        slot_ptr.write_volatile(detour_pad_apply as *const () as usize);
        PAD_HOOK_INSTALLED.store(true, Ordering::Release);

        let mut dummy = PAGE_PROTECTION_FLAGS::default();
        let _ = VirtualProtect(
            slot_ptr as *const c_void,
            size_of::<usize>(),
            old_prot,
            &mut dummy,
        );

        logger::always(&format!(
            "Hooked pad apply slot @ 0x{slot_addr:X} (prev=0x{current:X})"
        ));
        Ok(())
    }
}

unsafe extern "system" fn detour_xinput_set_state(
    user_index: u32,
    vibration: *const XINPUT_VIBRATION,
) -> u32 {
    if user_index == 0 && !vibration.is_null() {
        let vib = *vibration;
        if (vib.wLeftMotorSpeed != 0 || vib.wRightMotorSpeed != 0)
            && !LOGGED_FIRST_BODY.swap(true, Ordering::Relaxed)
        {
            logger::info(&format!(
                "Observed XInputSetState body rumble (L={}, R={})",
                vib.wLeftMotorSpeed, vib.wRightMotorSpeed
            ));
        }
        let prev_l = BODY_LEFT_MOTOR.swap(vib.wLeftMotorSpeed, Ordering::Relaxed);
        let prev_r = BODY_RIGHT_MOTOR.swap(vib.wRightMotorSpeed, Ordering::Relaxed);
        if prev_l != vib.wLeftMotorSpeed || prev_r != vib.wRightMotorSpeed {
            let eff = snapshot_effects();
            if eff.left != TriggerEffect::Off || eff.right != TriggerEffect::Off {
                wake_worker();
            }
        }
    }

    let orig = ORIG_XINPUT_SET_STATE.load(Ordering::Acquire);
    if orig != 0 {
        let orig_fn: XInputSetStateFn = std::mem::transmute(orig);
        orig_fn(user_index, vibration)
    } else {
        0
    }
}

static SDL3_XINPUT_IAT_SLOT: AtomicUsize = AtomicUsize::new(0);
static SDL3_ORIG_XINPUT: AtomicUsize = AtomicUsize::new(0);

unsafe fn hook_xinput_in_module(
    base: usize,
    tag: &str,
    slot_store: &AtomicUsize,
    orig_store: &AtomicUsize,
) -> Result<(), String> {
    let dos = &*(base as *const IMAGE_DOS_HEADER);
    if dos.e_magic != 0x5A4D {
        return Err(format!("{tag} DOS magic invalid"));
    }
    let nt = &*((base + dos.e_lfanew as usize) as *const IMAGE_NT_HEADERS64);
    if nt.Signature != 0x0000_4550 {
        return Err(format!("{tag} PE signature invalid"));
    }

    let import_dir = nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT.0 as usize];
    if import_dir.VirtualAddress == 0 || import_dir.Size == 0 {
        return Err(format!("{tag} has no import directory"));
    }

    let mut desc = (base + import_dir.VirtualAddress as usize) as *const IMAGE_IMPORT_DESCRIPTOR;
    while (*desc).Name != 0 {
        let dll_name_ptr = (base + (*desc).Name as usize) as *const i8;
        let dll_name = CStr::from_ptr(dll_name_ptr).to_string_lossy();
        if dll_name.eq_ignore_ascii_case("xinput1_4.dll")
            || dll_name.eq_ignore_ascii_case("xinput1_3.dll")
            || dll_name.eq_ignore_ascii_case("xinput9_1_0.dll")
        {
            let oft = if (*desc).Anonymous.OriginalFirstThunk != 0 {
                (*desc).Anonymous.OriginalFirstThunk
            } else {
                (*desc).FirstThunk
            };
            let mut orig_thunk = (base + oft as usize) as *const u64;
            let mut iat_thunk = (base + (*desc).FirstThunk as usize) as *mut usize;

            while *orig_thunk != 0 {
                let val = *orig_thunk;
                if (val & (1u64 << 63)) == 0 {
                    let ibn = (base + val as usize) as *const IMAGE_IMPORT_BY_NAME;
                    let sym_name =
                        CStr::from_ptr((*ibn).Name.as_ptr() as *const i8).to_string_lossy();
                    if sym_name == "XInputSetState" {
                        let iat_addr = iat_thunk as usize;
                        let orig_fn = iat_thunk.read_volatile();
                        let mut old_prot = PAGE_PROTECTION_FLAGS::default();
                        VirtualProtect(
                            iat_thunk as *const c_void,
                            size_of::<usize>(),
                            PAGE_READWRITE,
                            &mut old_prot,
                        )
                        .map_err(|e| {
                            format!("VirtualProtect on {tag} XInputSetState IAT failed: {e}")
                        })?;

                        slot_store.store(iat_addr, Ordering::Release);
                        orig_store.store(orig_fn, Ordering::Release);
                        iat_thunk.write_volatile(detour_xinput_set_state as *const () as usize);

                        let mut dummy = PAGE_PROTECTION_FLAGS::default();
                        let _ = VirtualProtect(
                            iat_thunk as *const c_void,
                            size_of::<usize>(),
                            old_prot,
                            &mut dummy,
                        );

                        logger::always(&format!(
                            "Hooked {tag} XInputSetState IAT @ 0x{iat_addr:X} (orig=0x{orig_fn:X})"
                        ));
                        return Ok(());
                    }
                }
                orig_thunk = orig_thunk.add(1);
                iat_thunk = iat_thunk.add(1);
            }
        }
        desc = desc.add(1);
    }

    Err(format!("{tag}: XInputSetState not found in IAT"))
}

pub fn try_hook_sdl_xinput_iat() {
    if SDL3_XINPUT_IAT_SLOT.load(Ordering::Acquire) != 0 {
        return;
    }
    unsafe {
        if let Ok(sdl) = GetModuleHandleW(windows::core::w!("SDL3.dll")) {
            let _ = hook_xinput_in_module(
                sdl.0 as usize,
                "SDL3.dll",
                &SDL3_XINPUT_IAT_SLOT,
                &SDL3_ORIG_XINPUT,
            );
        }
    }
}

pub fn install_xinput_iat_hook() -> Result<(), String> {
    if XINPUT_HOOK_INSTALLED.load(Ordering::Acquire) {
        return Ok(());
    }

    unsafe {
        let exe: HMODULE = GetModuleHandleW(PCWSTR::null())
            .map_err(|e| format!("GetModuleHandleW(NULL) failed: {e}"))?;
        hook_xinput_in_module(
            exe.0 as usize,
            "host",
            &XINPUT_IAT_SLOT,
            &ORIG_XINPUT_SET_STATE,
        )?;
        XINPUT_HOOK_INSTALLED.store(true, Ordering::Release);

        if let Ok(sdl) = GetModuleHandleW(windows::core::w!("SDL3.dll")) {
            let _ = hook_xinput_in_module(
                sdl.0 as usize,
                "SDL3.dll",
                &SDL3_XINPUT_IAT_SLOT,
                &SDL3_ORIG_XINPUT,
            );
        }
        Ok(())
    }
}

pub fn uninstall_all() {
    unsafe {
        if PAD_HOOK_INSTALLED.swap(false, Ordering::AcqRel) {
            let slot_addr = PAD_SLOT_ADDR.load(Ordering::Acquire);
            let prev = PREV_PAD_APPLY.load(Ordering::Acquire);
            if slot_addr != 0 && prev != 0 {
                let slot_ptr = slot_addr as *mut usize;
                let current = slot_ptr.read_volatile();
                if current == (detour_pad_apply as *const () as usize) {
                    let mut old_prot = PAGE_PROTECTION_FLAGS::default();
                    if VirtualProtect(
                        slot_ptr as *const c_void,
                        size_of::<usize>(),
                        PAGE_READWRITE,
                        &mut old_prot,
                    )
                    .is_ok()
                    {
                        slot_ptr.write_volatile(prev);
                        let mut dummy = PAGE_PROTECTION_FLAGS::default();
                        let _ = VirtualProtect(
                            slot_ptr as *const c_void,
                            size_of::<usize>(),
                            old_prot,
                            &mut dummy,
                        );
                    }
                }
            }
        }

        if XINPUT_HOOK_INSTALLED.swap(false, Ordering::AcqRel) {
            for (slot_store, orig_store) in [
                (&XINPUT_IAT_SLOT, &ORIG_XINPUT_SET_STATE),
                (&SDL3_XINPUT_IAT_SLOT, &SDL3_ORIG_XINPUT),
            ] {
                let iat_addr = slot_store.load(Ordering::Acquire);
                let orig = orig_store.load(Ordering::Acquire);
                if iat_addr != 0 && orig != 0 {
                    let iat_ptr = iat_addr as *mut usize;
                    let current = iat_ptr.read_volatile();
                    if current == (detour_xinput_set_state as *const () as usize) {
                        let mut old_prot = PAGE_PROTECTION_FLAGS::default();
                        if VirtualProtect(
                            iat_ptr as *const c_void,
                            size_of::<usize>(),
                            PAGE_READWRITE,
                            &mut old_prot,
                        )
                        .is_ok()
                        {
                            iat_ptr.write_volatile(orig);
                            let mut dummy = PAGE_PROTECTION_FLAGS::default();
                            let _ = VirtualProtect(
                                iat_ptr as *const c_void,
                                size_of::<usize>(),
                                old_prot,
                                &mut dummy,
                            );
                        }
                    }
                }
            }
        }
    }
}
