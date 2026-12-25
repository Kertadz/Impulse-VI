> **English** | [Русский](README.ru.md)

# Impulse VI

[Configure trigger vibration](https://kertadz.github.io/Impulse-VI/?lang=en) · [Download the Windows build](https://github.com/Kertadz/Impulse-VI/releases/latest)

Xbox Impulse Trigger (`LT` / `RT`) mod for **GTA VI / VODKA** on Windows x64, written in Rust.

The game controls the grips. The mod sends LT and RT through [SDL_RumbleGamepadTriggers](https://wiki.libsdl.org/SDL3/SDL_RumbleGamepadTriggers) in the host's SDL3. Both triggers responded on a physical GameSir G7 Pro in the standalone test with the host SDL3 library. In-game feel still needs verification.

## How It Works

Based on inspection of VODKA `0.9.1` (`vodka.exe`, `vise_core.dll`, `ViceHook.dll`, `xinput1_4.dll`, `SDL3.dll`):

1. **DualSense Effect Source (`game_scarlett_master.exe` build `1.0.2.1`):**
   - `vodka.exe` hooks the title's pad-apply function pointer slot at `game_base + 0x065F1CF0` (original RVA `0x00C16250`) to forward `L2` (`target = 2`) and `R2` (`target = 3`) DualSense effect objects (kinds `2..=9`: `Off`, `Feedback`, `Weapon`, `SectionFeedback`, `MultiFeedback`, `SlopeFeedback`, `Vibration`).
   - When only an Xbox controller is connected, `vodka.exe` keeps its PlayStation forwarder in standby. `impulse_vi.asi` chain-hooks `[game_base + 0x065F1CF0]` cleanly alongside `vodka.exe` to observe those exact effect parameters and translate their strength and rhythm (including trigger-zone evaluation, weapon break pulse, and vibration frequency in Hz) onto Xbox `LeftTrigger` and `RightTrigger` motors.
   - `impulse_vi.asi` does **not** invent synthetic rumble from trigger presses or vehicle RPM; when no game effect is active, trigger motors remain at `0.0`.
2. **Native grip rumble**
   - The game owns grip timing and intensity. The mod sends only LT and RT to an already-open SDL3 gamepad. It waits for a compatible device if SDL3 does not report independent trigger rumble.
   - The GameSir G7 Pro preset uses a lighter LT, a short accent when moving into a firmer zone, and a single shot kick followed by a smooth fade. Releasing the trigger cancels resistance. Vibration effects follow the game's cadence.
3. **Standalone Loader Compatibility:**
   - Uses `DllMain` with zero external `.lib` dependencies or version-locked `vise_plugin_init` exports, so the same `impulse_vi.asi` loads cleanly in **VODKA\mods\** (native loader) or **VODKA\plugins\** (VISE plain ASI).

## Requirements

- **OS:** Windows 10 or Windows 11 (x64)
- **SDL3:** enable SDL3 in VODKA. The host must open a gamepad advertising trigger rumble.
- **Game / Runtime:** VODKA (`0.9.1` verified) running build `1.0.2.1` (`game_scarlett_master.exe`)
- **Controller:** Xbox One / Xbox Series X|S / compatible GIP controller with Impulse Triggers
  - *Third-party 1000 Hz controllers (e.g. GameSir G7 Pro):* must be set to **250 Hz or 500 Hz** (GIP / `"Xbox One Game Controller"` mode), because 1000 Hz switches them into legacy Xbox 360 (`XInput`) emulation without trigger motor channels.
- **For building from source:**
  - Rust toolchain (`x86_64-pc-windows-msvc`)
  - Visual Studio 2022 Build Tools (MSVC linker + Windows 10/11 SDK)

## Building from Source

```powershell
cargo test --workspace
cargo build --release --workspace
```

Outputs:
- `target\release\impulse_vi.dll` (rename/copy as `impulse_vi.asi`)
- `target\release\impulse-vi-trigger-test.exe`

*(If `link.exe` is not on your default `PATH`, run from an **x64 Native Tools Command Prompt for VS 2022** or initialize `vcvars64.bat` first.)*

## Installation

1. Extract the release archive.
2. *(Optional)* Test your controller hardware first by running `tools\impulse-vi-trigger-test.exe` while keeping the test window focused.
3. Copy `impulse_vi.asi` and `impulse_vi.ini` into the existing `VODKA\mods` directory.
4. For diagnostics set `debug_log = true` in the INI before launching. The log appears at `VODKA\mods\impulse_vi.log`.

## Configuration (`impulse_vi.ini`)

The mod reads and creates `impulse_vi.ini` only in `VODKA\mods`, including when loaded through `plugins`. It reloads settings once a second during play. If the folder is unavailable, built-in defaults apply. `debug_log = false` disables all log file creation and writes.

Open the [configurator](https://kertadz.github.io/Impulse-VI/?lang=en) or use the standalone `configurator.html` in the release ZIP. It works offline.

1. Choose **Open INI** and select `VODKA\mods\impulse_vi.ini` to start from your existing settings.
2. Set LT and RT from 0% to 150%. The − and + buttons change strength by five percentage points. **Link triggers** sets both to the same value on the next adjustment.
3. Try **G7 Pro · Strong** (115% LT, 120% RT). Profiles keep your input driver and controller selection. The chart predicts output, capped at the motor limit.
4. Use **Save to mods** and choose `VODKA\mods`. If the browser cannot write directly, copy the preview into `impulse_vi.ini`. Restart the game after changing WGI mode.

```ini
[general]
enabled = true
debug_log = false
sdl_wgi = true
resistance_scale = 0.75
vibration_scale = 0.80

[triggers]
gamepad_index = -1
left_intensity = 0.75
right_intensity = 0.85

[tuning]
erm_floor = 0.22
curve_exponent = 1.10
weapon_pulse_ms = 80
bite_pulse_ms = 40
rest_deadzone = 0.04
```

- `enabled`: set `false` to disable trigger vibration without removing the `.asi`.
- `debug_log`: set `true` to write verbose effect transitions to `impulse_vi.log`.
- `sdl_wgi`: request Windows.Gaming.Input before the host initializes SDL3 controllers. XInput can expose only the grip motors on the G7 Pro. Set `false` to let the host select the driver. Restart the game to apply this setting.
- `gamepad_index`: `-1` selects automatically. Values `0..=15` select a slot in the SDL3 list. Check a previously pinned WGI index when upgrading.
- `left_intensity` / `right_intensity`: independent LT and RT multipliers (`0.0..=1.5`).
- `resistance_scale`: intensity scaling for resistance-style DualSense effects (`Feedback`, `MultiFeedback`, `SlopeFeedback`, `Weapon` take-up, `0.0..=1.5`).
- `vibration_scale`: intensity scaling for vibrating DualSense effects (`Vibration`, `0.0..=1.5`).
- `erm_floor`: minimum drive floor (`0.00..=0.60`) so light DualSense strengths (`1..=2`) overcome trigger motor friction.
- `curve_exponent`: response curve exponent (`0.40..=2.00`); lower values boost light forces, higher values sharpen heavy walls.
- `weapon_pulse_ms`: total `Weapon` break kick duration (`25..=200` ms).
- `bite_pulse_ms`: tactile step accent duration when entering firmer resistance zones (`15..=150` ms).
- `rest_deadzone`: pull threshold for quiet resistance at rest (`0.00..=0.20`).

## Uninstallation

Remove the installed `impulse_vi.asi` and any `impulse_vi.ini` and `impulse_vi.log` files from `VODKA\mods`.

## Known Limitations

- **No physical resistance:** Xbox Impulse Triggers only contain vibration motors, not motorized resistance like DualSense. Effects are mapped to vibration intensity and rhythm.
- **Window focus.** Switching away from the game stops trigger effects.
- **XInput / Xbox 360 mode:** Controllers enumerating as `"Xbox 360 Controller for Windows"` (such as GameSir G7 Pro at `1000 Hz`, `VID=3537, PID=100A`) do not expose trigger motor channels to Windows.
- **Build specificity:** The pad-apply slot RVA (`0x065F1CF0`) targets `game_scarlett_master.exe` build `1.0.2.1` (COFF timestamp `0x6AF783D4`, image size `0x0B06C200`). If the slot is not active when only an Xbox pad is connected, `impulse_vi.log` will report whether `PadEffect` calls arrived.

## GameSir G7 Pro check

- On GameSir G7 Pro, check trigger support in SDL3 using GIP mode. Look for `SDL3 trigger output ready` (`debug_log = true`) in the log when the first effect arrives.
- Drive the same stretch with `enabled = false` and `enabled = true`, allowing a second for reload. Compare grip strength and timing, then test LT and RT individually.

## License

Licensed under the [MIT License](LICENSE).
