**English** · [Русский](README.ru.md)

# Impulse VI

**[Download v1.2.0 for Windows x64](https://github.com/Kertadz/Impulse-VI/releases/download/v1.2.0/Impulse-VI-v1.2.0-win64.zip)** · [Release notes](https://github.com/Kertadz/Impulse-VI/releases/tag/v1.2.0)

Impulse VI translates GTA VI’s adaptive trigger effects into independent **LT and RT vibration** on Xbox and GameSir controllers when playing through VODKA. You can feel the trigger firm up as you squeeze, then get a short kick that fades after the shot. The game controls the timing and strength of grip rumble.

![Impulse VI configurator with the G7 Pro Strong profile at 115% LT and 120% RT](docs/images/configurator-en.png)

## Install or upgrade

You need **Windows 10 or 11 x64**, VODKA with SDL3 enabled, and a controller with separate trigger motors. The mod targets `game_scarlett_master.exe` build `1.0.2.1`. VODKA `0.9.1` was the reference for the effect hook. Other builds may not pass effects to the mod.

1. Close the game and extract the [release ZIP](https://github.com/Kertadz/Impulse-VI/releases/download/v1.2.0/Impulse-VI-v1.2.0-win64.zip). Under **Assets**, choose `Impulse-VI-v1.2.0-win64.zip`. The **Source code** archives do not contain the compiled mod.
2. Copy the archive’s `mods` folder into the directory containing `vodka.exe`. Check for `VODKA\mods\impulse_vi.asi` and `VODKA\mods\impulse_vi.ini`.
3. Connect your controller, launch the game, and try aiming and firing. The mod plays effects sent by the game. Pressing a trigger in a menu may produce no vibration.

**Upgrading from v1.0.0 or v1.1.0?** Add `impulse-vi-configurator.exe`, replace `impulse_vi.asi` and keep your existing `impulse_vi.ini`. If your ASI is in `plugins`, update it there and keep just one copy. Settings and logs belong in `VODKA\mods` regardless of the loader. With multiple pads, start with `gamepad_index = -1` because v1.2.0 uses SDL3 controller indices.

## Preview the triggers without launching the game

Run `mods\impulse-vi-configurator.exe`. It uses the emulator's existing `SDL3.dll` one folder above `mods` and the Microsoft Edge WebView2 Runtime. If the build includes `WebView2Loader.dll`, keep it next to the EXE. The app keeps its private WebView profile in `Impulse-VI.WebView2` beside the EXE.

1. Choose **Open INI** and select your current `mods\impulse_vi.ini`. Adjust LT and RT. The preview uses your current slider values before you save.
2. Choose **LT**, **RT** or **Both**. A separate window sends three pulses over 1.2 seconds. Close it to stop the test. Each button shows the motor output for a level 3 of 8 signal. The sliders set the gain applied to effects.
3. For the G7 Pro, choose **Test by squeezing a trigger**. Keep the small window active. Release both triggers, then squeeze LT and RT in turn. Watch each trigger's travel in percent. Closing the window or switching away stops the test. The window closes after 30 seconds.

## Adjust vibration strength

1. Launch `mods\impulse-vi-configurator.exe`. Choose **Open INI** and select your current `VODKA\mods\impulse_vi.ini`.
2. Adjust LT and RT independently. Select **Link triggers** to set both to the same strength the next time you move either slider.
3. Choose **Save to mods** and select the `VODKA\mods` folder. If your browser cannot write directly, expand the INI preview and paste the text into the file yourself.

The mod reloads settings about once a second. **Restart the game** after changing `sdl_wgi`.

| Starting point | LT | RT |
| --- | ---: | ---: |
| Stock INI in the ZIP | 75% | 85% |
| **G7 Pro · Strong** preset | 115% | 120% |

**0%** mutes one trigger. **100%** keeps the original signal strength. Values up to **150%** boost lighter effects. Once the motor reaches its limit, raising the slider further cannot make that hit stronger. For a more noticeable shot, increase **Shot duration**.

<details>
<summary>Manual INI settings</summary>

See the [bundled impulse_vi.ini](docs/impulse_vi.ini). To change just the trigger intensities, edit two lines in the existing `[triggers]` section. For 115% LT and 120% RT, set `left_intensity = 1.15` and `right_intensity = 1.20`. The full preset also changes pulse shape and timing.

| Setting | What it controls |
| --- | --- |
| `enabled` | Set to `false` to stop trigger effects. |
| `sdl_wgi` | `true` requests Windows.Gaming.Input before SDL3 initializes controllers. With `false`, the game selects the driver. |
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

## If the grips rumble but the triggers stay quiet

1. **Check controller mode.** On a GameSir G7 Pro, start with Xbox One / GIP mode at 250 or 500 Hz in GameSir Nexus. Windows may hide the independent LT and RT channels if it sees an Xbox 360 controller.
2. **Check SDL3 input.** Set `sdl_wgi = true` and `enabled = true` under `[general]`, then restart the game. Keep the game in the foreground during the test.
3. **Test the motors outside the game.** Run `tools\impulse-vi-trigger-test.exe` from the extracted archive and keep the test window focused. You should feel LT, then RT, then both. The tool can use WGI directly. The in-game mod needs SDL3 to expose trigger support.
4. **If the standalone test passes but the game stays quiet**, set `debug_log = true` before launching. Aim and fire, then check `VODKA\mods\impulse_vi.log`. Look for `SDL3 trigger output ready` to confirm that the mod found a compatible controller. The `L2` and `R2` entries show which effects the game sent.

In a standalone test with VODKA’s SDL3 library, both G7 Pro triggers vibrated when pressed with WGI enabled. In XInput mode, SDL3 exposed only the grip motors on the same controller.

## How it works

Impulse VI reads the game’s L2 and R2 effects and maps them to pulse strength and timing through [SDL_RumbleGamepadTriggers](https://wiki.libsdl.org/SDL3/SDL_RumbleGamepadTriggers). The motors simulate changes in resistance through vibration. They cannot physically block trigger travel. The mod stops trigger effects when the game loses focus.

The INI and optional log stay in `VODKA\mods`. With `debug_log = false` the mod skips all log creation and writes. If the folder is unavailable, the mod uses built-in defaults.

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
