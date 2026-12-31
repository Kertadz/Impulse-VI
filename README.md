[Русский](README.ru.md) · **English**

# Impulse VI 1.3.0

Tune Xbox and GameSir vibration for GTA VI on Windows x64. Impulse VI translates L2 and R2 effects into trigger pulses and provides independent left and right grip controls.

[Published builds](https://github.com/Kertadz/Impulse-VI/releases) · [Installation guide](docs/INSTALL.txt)

## Installation

1. Close the game. Back up the previous plugin and INI. Rename a separate `xbox-grips-092.asi` to `xbox-grips-092.asi.off`.
2. Copy the contents of `mods` into the port's mods folder. Keep one ASI. Keep WebView2Loader.dll beside the configurator if supplied. Preserve your INI when upgrading.
3. Enable ASI loading and SDL3 in the host. Open `mods\impulse-vi-configurator.exe`. The offline app uses WebView2 and opens the adjacent INI automatically. Reopen it after external edits.

| Port | Setup |
| --- | --- |
| VODKA, Continued, Tequila | Use `mods` beside the EXE. Impulse VI takes priority over duplicate trigger commands while its effects run. |
| Suspect Classic | Use `%LOCALAPPDATA%\Suspect\mods`. The plugin uses the active runtime's SDL3. The preview chooses the latest installed Classic version. |
| Larp More Better, UltraCore, other builds | Experimental. Requires ASI loading, compatible SDL3 and matching game effects. The plugin also recognizes a shared mods folder one level above a bin or UltraCore directory. |
| Suspect Native, Tequila Native | The plugin skips these processes. Suspect Native has its own trigger support. |

Tests cover directory layouts and virtual gamepads. Physical in-game support varies by build and driver. Target game build 1.0.2.1.

## Setup and preview

- Comfort, Realism, Sport and GameSir G7 Pro adjust all four motors. Undo restores saved values. Defaults restores the bundled settings.
- With the game closed, test LT, RT and each grip independently. Grip previews use half input with the selected limit. The press test lasts up to 30 seconds. Close the test or switch windows to stop.
- Save changes. Strength updates within about one second. Restart the game for WGI or Xbox mixer changes. The G7 Pro preset uses LT 115% and RT 120%. The bundled INI uses 75% and 85%.
- Set all three grip controls to 100% to keep the original input. For silent grips set the limit to 0% with the mod enabled. The filter applies to the selected SDL3 gamepad.
- The Xbox option skips the DualSense mixer in stock VODKA 0.9.2 for this session. Turn it off and restart before using a DualSense.

<details>
<summary>Manual INI settings</summary>

See the [bundled impulse_vi.ini](docs/impulse_vi.ini). To change just the trigger intensities, edit two lines in the existing `[triggers]` section. For 115% LT and 120% RT, set `left_intensity = 1.15` and `right_intensity = 1.20`. The full preset also changes pulse shape and timing.

| Setting | What it controls |
| --- | --- |
| `grip_left`, `grip_right`, `grip_limit` | Independent gain and shared cap, 0 to 1. |
| `xbox_mix` | Xbox mixer workaround for stock VODKA 0.9.2. |
| `enabled` | Set to `false` to stop trigger effects. |
| `prefer_wgi` | Default `false`. If your G7 Pro has silent LT/RT, request WGI at startup and restart the game. The legacy `sdl_wgi` key is ignored. |
| `gamepad_index` | Use `-1` for automatic selection or `0` to `15` for a specific SDL3 slot. |
| `left_intensity`, `right_intensity` | Overall LT and RT strength, independently adjustable from `0.0` to `1.5`. |
| `resistance_scale` | Strength of sustained resistance and weapon take-up, from `0.0` to `1.5`. |
| `vibration_scale` | Strength of rhythmic pulses, from `0.0` to `1.5`. |
| `weapon_pulse_ms` | Shot kick duration including decay, from 25 to 200 ms. |
| `bite_pulse_ms` | Length of the accent when entering a firmer zone, from 15 to 150 ms. |
| `erm_floor` | Minimum motor drive for light signals, from `0.00` to `0.60`. |
| `curve_exponent` | Below `1.0` boosts light effects. Above `1.0` emphasizes strong effects. Range: `0.40` to `2.00`. |
| `rest_deadzone` | Trigger travel before resistance starts, from `0.00` to `0.20`. |
| `debug_log` | Set to `true` to log diagnostics to `VODKA\mods\impulse_vi.log`. Off by default. |

</details>

After 45 seconds with a steady effect and unchanged trigger position, output stops. Move the trigger to resume.

## If the grips rumble but the triggers stay quiet

1. **Check controller mode.** On a GameSir G7 Pro, start with Xbox One / GIP mode at 250 or 500 Hz in GameSir Nexus. Windows may hide the independent LT and RT channels if it sees an Xbox 360 controller.
2. **Check trigger support.** Set `enabled = true`. If SDL3 only exposes grip rumble, set `prefer_wgi = true` in `[general]` and restart the game. An already initialized SDL driver stays active. On Vodka Continued Legacy only, this preference also disables DirectInput for the game process to help with wireless Xbox detection at startup. Leave it off for DirectInput devices. When enabled, the mod requests trigger effects on Continued Legacy unless `LARP_DS_TRIGGERS` is already set.
3. **Test the motors outside the game.** Run `tools\impulse-vi-trigger-test.exe` from the extracted archive and keep the test window focused. You should feel LT, then RT, then both. The tool can use WGI directly. The in-game mod needs SDL3 to expose trigger support.
4. **If the standalone test passes but the game stays quiet**, set `debug_log = true` before launching. Aim and fire, then check `VODKA\mods\impulse_vi.log`. Look for `SDL3 trigger output ready` to confirm that the mod found a compatible controller. The `L2` and `R2` entries show which effects the game sent.

In a standalone test with VODKA’s SDL3 library, both G7 Pro triggers vibrated when pressed with WGI enabled. In XInput mode, SDL3 exposed only the grip motors on the same controller.

<details>
<summary>Build compatibility and game effects</summary>

The mod reads L2 and R2 parameters from `Pad::Apply` and maps `Feedback`, `MultiFeedback`, `SlopeFeedback`, `Weapon` and `Vibration` effects to trigger commands. An `Off` effect stops the corresponding trigger. If L2/R2 events disappear after a game update, compare your build with the [compatibility checks](crates/impulse-asi/src/hooks.rs) and review the [effect mapping](crates/impulse-asi/src/effects.rs).

</details>

## Build from source

Install Rust for `x86_64-pc-windows-msvc`, Visual Studio 2022 Build Tools with MSVC, and the Windows SDK. From the repository root in **x64 Native Tools Command Prompt**, run:

```powershell
cargo test --workspace --locked
cargo build --release --workspace --locked
```

Copy `target\release\impulse_vi.dll` as `impulse_vi.asi`. The test utility is at `target\release\impulse-vi-trigger-test.exe`. Copy `target\release\impulse-vi-configurator.exe` to `mods` to test the triggers.

## Uninstall

Close the game and the configurator. Remove `impulse-vi-configurator.exe`, the `Impulse-VI.WebView2` folder and `WebView2Loader.dll` if included with the EXE. Remove the installed `impulse_vi.asi`. Delete `impulse_vi.ini` and `impulse_vi.log` from `VODKA\mods` if you no longer need them.

[MIT License](LICENSE)

[MinHook](docs/THIRD-PARTY.txt)
