> **English** | [Русский](README.ru.md)

# Impulse VI

Xbox Impulse Trigger (`LT` / `RT`) mod for **GTA VI / VODKA** on Windows x64, written in Rust.

Impulse VI preserves the game's existing Xbox grip/body rumble (`XInputSetState`) while translating the title's native DualSense adaptive trigger effects (`L2` / `R2`) into independent `LeftTrigger` and `RightTrigger` vibration via `Windows.Gaming.Input`.

> **Current status (`v0.1.0-alpha.1`):**
> - **Trigger hardware test (`impulse-vi-trigger-test.exe`):** Built, unit-tested, and hardware-verified on a **GameSir G7 Pro** (`250 Hz` GIP mode, `VID=3537, PID=1004`).
> - **`.asi` mod (`impulse_vi.asi`):** Built, unit-tested, and live-verified in **GTA VI / VODKA `0.9.1`** (`game_scarlett_master.exe` build `1.0.2.1`) on **GameSir G7 Pro** (`250 Hz` GIP mode): `XInputSetState` IAT hook, `PadEffect` slot chain-hook, and WGI `LeftTrigger`/`RightTrigger` rumble active in-game.

## How It Works

Based on inspection of VODKA `0.9.1` (`vodka.exe`, `vise_core.dll`, `ViceHook.dll`, `xinput1_4.dll`, `SDL3.dll`):

1. **DualSense Effect Source (`game_scarlett_master.exe` build `1.0.2.1`):**
   - `vodka.exe` hooks the title's pad-apply function pointer slot at `game_base + 0x065F1CF0` (original RVA `0x00C16250`) to forward `L2` (`target = 2`) and `R2` (`target = 3`) DualSense effect objects (kinds `2..=9`: `Off`, `Feedback`, `Weapon`, `SectionFeedback`, `MultiFeedback`, `SlopeFeedback`, `Vibration`).
   - When only an Xbox controller is connected, `vodka.exe` keeps its PlayStation forwarder in standby. `impulse_vi.asi` chain-hooks `[game_base + 0x065F1CF0]` cleanly alongside `vodka.exe` to observe those exact effect parameters and translate their strength and rhythm (including trigger-zone evaluation, weapon break pulse, and vibration frequency in Hz) onto Xbox `LeftTrigger` and `RightTrigger` motors.
   - `impulse_vi.asi` does **not** invent synthetic rumble from trigger presses or vehicle RPM; when no game effect is active, trigger motors remain at `0.0`.
2. **Body Rumble Preservation (`SDL_RumbleGamepad` + `XInputSetState` Hooks):**
   - `vodka.exe` drives Xbox grip motors via `SDL3.dll!SDL_RumbleGamepad` (or `xinput1_4.dll!XInputSetState` fallback when `SDL3.dll` is disabled).
   - Because `Windows::Gaming::Input::Gamepad::SetVibration` writes all four motors (`LeftMotor`, `RightMotor`, `LeftTrigger`, `RightTrigger`) together, `impulse_vi.asi` hooks both `SDL_RumbleGamepad` (including `duration_ms` expiry) and `XInputSetState` IAT, forwarding calls unchanged while preserving active body motor speeds inside every `SetVibration` update.
3. **Standalone Loader Compatibility:**
   - Uses `DllMain` with zero external `.lib` dependencies or version-locked `vise_plugin_init` exports, so the same `impulse_vi.asi` loads cleanly in **VODKA\mods\** (native loader) or **VODKA\plugins\** (VISE plain ASI).

## Requirements

- **OS:** Windows 10 or Windows 11 (x64)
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
3. Copy `mods\impulse_vi.asi` and `mods\impulse_vi.ini` into your `VODKA\mods\` folder (recommended) or `VODKA\plugins\` folder.
4. Start the game and check `impulse_vi.log` in the same folder for hook initialization and effect logs.

## Configuration (`impulse_vi.ini`)

Created automatically next to `impulse_vi.asi` if missing, and reloaded roughly once per second during play.

You can tune all options visually using the **[Interactive Trigger Configurator](https://kertadz.github.io/Impulse-VI/)** (or open `configurator.html` / `docs/index.html` locally in any browser, including direct save to `mods\impulse_vi.ini`):

```ini
[general]
enabled = true
debug_log = false
resistance_scale = 0.90
vibration_scale = 1.00

[triggers]
gamepad_index = -1
left_intensity = 1.00
right_intensity = 1.00

[tuning]
erm_floor = 0.28
curve_exponent = 0.85
weapon_pulse_ms = 95
bite_pulse_ms = 55
rest_deadzone = 0.03
```

- `enabled`: set `false` to disable trigger vibration without removing the `.asi`.
- `debug_log`: set `true` to write verbose effect transitions to `impulse_vi.log`.
- `gamepad_index`: `-1` (Auto, prioritizes active non-Xbox-360 GIP pads) or `0..=15` to pin a specific controller index.
- `left_intensity` / `right_intensity`: independent LT and RT multipliers (`0.0..=1.5`).
- `resistance_scale`: intensity scaling for resistance-style DualSense effects (`Feedback`, `MultiFeedback`, `SlopeFeedback`, `Weapon` take-up, `0.0..=1.5`).
- `vibration_scale`: intensity scaling for vibrating DualSense effects (`Vibration`, `0.0..=1.5`).
- `erm_floor`: minimum drive floor (`0.00..=0.60`) so light DualSense strengths (`1..=2`) overcome trigger motor friction.
- `curve_exponent`: response curve exponent (`0.40..=2.00`); lower values boost light forces, higher values sharpen heavy walls.
- `weapon_pulse_ms`: total `Weapon` break kick duration (`25..=200` ms).
- `bite_pulse_ms`: tactile step accent duration when entering firmer resistance zones (`15..=150` ms).
- `rest_deadzone`: trigger pull threshold (`0.00..=0.20`) below which faint `1/8` preload stays quiet at rest.

## Uninstallation

Delete `impulse_vi.asi`, `impulse_vi.ini`, and `impulse_vi.log` from your `VODKA\mods\` (or `VODKA\plugins\`) folder. No game executables or saves are modified.

## Known Limitations

- **No physical resistance:** Xbox Impulse Triggers only contain vibration motors, not motorized resistance like DualSense. Effects are mapped to vibration intensity and rhythm.
- **Foreground focus requirement:** `Windows.Gaming.Input` suppresses vibration whenever the game window loses foreground focus (which also safely mutes triggers when Alt-Tabbing).
- **XInput / Xbox 360 mode:** Controllers enumerating as `"Xbox 360 Controller for Windows"` (such as GameSir G7 Pro at `1000 Hz`, `VID=3537, PID=100A`) do not expose trigger motor channels to Windows.
- **Build specificity:** The pad-apply slot RVA (`0x065F1CF0`) targets `game_scarlett_master.exe` build `1.0.2.1` (COFF timestamp `0x6AF783D4`, image size `0x0B06C200`). If the slot is not active when only an Xbox pad is connected, `impulse_vi.log` will report whether `PadEffect` calls arrived.

## Tested Controllers & Connections

- **GameSir G7 Pro (`VID=3537, PID=1004`, 250 Hz GIP mode):** Verified both via standalone `impulse-vi-trigger-test.exe` (`Windows.Gaming.Input`) and live in-game with `impulse_vi.asi` in **VODKA `0.9.1`** (`game_scarlett_master.exe` `1.0.2.1`, receiving `MultiFeedback` L2/R2 and `Weapon` R2 DualSense effects). At `1000 Hz` (`VID=3537, PID=100A`, Xbox 360 mode), trigger rumble is unavailable on Windows.

## License

Licensed under the [MIT License](LICENSE).
