> [English](README.md) | **Русский**

# Impulse VI

Мод импульсной вибрации курков Xbox (`LT` / `RT` Impulse Triggers) для **GTA VI / VODKA** под Windows x64 на Rust.

Impulse VI сохраняет штатную вибрацию корпуса контроллера (`XInputSetState`), а оригинальные эффекты адаптивных курков DualSense (`L2` / `R2`) из игры преобразует в независимую вибрацию левого и правого курков через `Windows.Gaming.Input`.

> **Текущий статус (`v0.1.0-alpha.1`):**
> - **Автономный тест курков (`impulse-vi-trigger-test.exe`):** собран, покрыт юнит-тестами и проверен на **GameSir G7 Pro** (режим `250 Hz` GIP, `VID=3537, PID=1004`).
> - **`.asi` мод (`impulse_vi.asi`):** собран, протестирован и подтверждён в игре **GTA VI / VODKA `0.9.1`** (`game_scarlett_master.exe` билд `1.0.2.1`) на **GameSir G7 Pro** (`250 Hz` GIP): работают IAT-хук `XInputSetState`, перехват слота `PadEffect` и независимая отдача `LT` / `RT` при стрельбе и прицеливании.

## Как это работает

По результатам анализа VODKA `0.9.1` (`vodka.exe`, `vise_core.dll`, `ViceHook.dll`, `xinput1_4.dll`, `SDL3.dll`):

1. **Источник эффектов DualSense (`game_scarlett_master.exe` билд `1.0.2.1`):**
   - `vodka.exe` перехватывает слот указателя применения эффектов контроллера по смещению `game_base + 0x065F1CF0` (оригинальный RVA `0x00C16250`) и передаёт объекты эффектов `L2` (`target = 2`) и `R2` (`target = 3`): `Off`, `Feedback`, `Weapon`, `Vibration`, `MultiFeedback`, `SlopeFeedback`.
   - Когда подключён только контроллер Xbox, `vodka.exe` держит пересылку на PS-геймпад в режиме ожидания. `impulse_vi.asi` аккуратно цепляется к `[game_base + 0x065F1CF0]` поверх цепочки `vodka.exe`, читает исходные параметры эффектов и переводит их силу, точки срыва (`Weapon`), переходы зон и ритмику на моторы `LeftTrigger` и `RightTrigger`.
   - `impulse_vi.asi` **не** подменяет эффекты игры выдуманной вибрацией от нажатия курков или оборотов двигателя: когда игровой эффект выключен, курки молчат (`0.0`).
2. **Сохранение обычной вибрации корпуса (`SDL_RumbleGamepad` + `XInputSetState`):**
   - Мод перехватывает как `SDL3.dll!SDL_RumbleGamepad` (с учётом таймера `duration_ms`), так и IAT `xinput1_4.dll!XInputSetState`, не меняя сами вызовы игры, и подставляет актуальные значения `LeftMotor` / `RightMotor` в каждый `WGI Gamepad::SetVibration` вместе с вычисленными значениями курков.
3. **Совместимость с загрузчиками:**
   - Мод использует стандартный `DllMain` без привязки к версии ABI `vise_plugin_init`, поэтому один и тот же `impulse_vi.asi` работает и в **VODKA\mods\** (встроенный загрузчик `vodka.exe`), и в **VODKA\plugins\** (VISE plain ASI).

## Требования

- **ОС:** Windows 10 или Windows 11 (x64)
- **Игра / среда:** VODKA (`0.9.1`), билд `1.0.2.1` (`game_scarlett_master.exe`)
- **Геймпад:** Xbox One / Xbox Series X|S / совместимый GIP-контроллер с Impulse Triggers
  - *Сторонние контроллеры на `1000 Hz` (например, GameSir G7 Pro):* переключите частоту опроса в **250 Hz или 500 Hz** в GameSir Nexus (режим `"Xbox One Game Controller"` / GIP). На `1000 Hz` такой контроллер эмулирует старый `"Контроллер Xbox 360 для Windows"`, где каналов вибрации курков в Windows нет.
- **Для сборки из исходников:**
  - Rust (`x86_64-pc-windows-msvc`)
  - Visual Studio 2022 Build Tools (компоновщик MSVC и Windows 10/11 SDK)

## Сборка из исходников

```powershell
cargo test --workspace
cargo build --release --workspace
```

Готовые бинарники:
- `target\release\impulse_vi.dll` (переименовать/скопировать как `impulse_vi.asi`)
- `target\release\impulse-vi-trigger-test.exe`

*(Если `link.exe` не в `PATH`, запускайте из **x64 Native Tools Command Prompt for VS 2022** или предварительно вызовите `vcvars64.bat`.)*

## Установка

1. Распакуйте архив релиза.
2. *(По желанию)* Сначала проверьте работу курков вашего геймпада утилитой `tools\impulse-vi-trigger-test.exe` (держа фокус на окне теста).
3. Скопируйте `mods\impulse_vi.asi` и `mods\impulse_vi.ini` в папку `VODKA\mods\` (рекомендуется) или в `VODKA\plugins\`.
4. Запустите игру и при необходимости проверьте `impulse_vi.log` рядом с `.asi`.

## Настройка (`impulse_vi.ini` и страница конфигуратора)

Файл `impulse_vi.ini` создаётся автоматически рядом с `impulse_vi.asi`, если отсутствует, и перечитывается примерно раз в секунду прямо во время игры (перезапускать игру не нужно).

Для удобной настройки с графиком кривой, пресетами и быстрым сохранением используйте **[Интерактивный конфигуратор](https://kertadz.github.io/Impulse-VI/)** (или откройте локально `configurator.html` из релиза / `docs/index.html` в браузере — в интерфейсе есть переключатель **RU / EN**):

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

### Описание параметров
- `enabled`: включить (`true`) или выключить (`false`) вибрацию курков без удаления `.asi`.
- `debug_log`: записывать подробные переходы эффектов в `impulse_vi.log` (по умолчанию выключено, `false`).
- `gamepad_index`: выбор геймпада в WGI (`-1` — автоматически активный GIP-контроллер, `0..=15` — конкретный индекс).
- `left_intensity` / `right_intensity`: независимая сила левого (`LT`) и правого (`RT`) курков (`0.0..=1.5`).
- `resistance_scale`: масштаб эффектов сопротивления DualSense (`Feedback`, `MultiFeedback`, `SlopeFeedback`, преднатяг `Weapon`, `0.0..=1.5`).
- `vibration_scale`: масштаб ритмических эффектов вибрации (`Vibration`, `0.0..=1.5`).
- `erm_floor`: минимальный порог раскрутки моторчиков (`0.00..=0.60`), чтобы слабые силы DualSense (`1..=2`) ощущались и не глохли.
- `curve_exponent`: экспонента кривой отклика (`0.40..=2.00`); ниже `1.0` усиливает лёгкие эффекты, выше `1.0` сильнее выделяет тяжёлые упоры.
- `weapon_pulse_ms`: длительность импульса выстрела в эффекте `Weapon` (`25..=200` мс).
- `bite_pulse_ms`: длительность акцента при переходе в более жёсткую зону сопротивления (`15..=150` мс).
- `rest_deadzone`: ход курка (`0.00..=0.20`), ниже которого слабая фоновая преднагрузка (`1/8`) не шумит в покое.

## Удаление

Удалите файлы `impulse_vi.asi`, `impulse_vi.ini` и `impulse_vi.log` из папки `VODKA\mods\` (или `VODKA\plugins\`). Файлы игры и сохранения не изменяются.

## Известные ограничения

- **Нет физического сопротивления:** в курках Xbox стоят вибромоторы (ERM), а не моторизованные стопоры, как в DualSense. Эффекты передаются через силу, ступеньки зон, срыв выстрела и ритмику вибрации.
- **Фокус окна:** `Windows.Gaming.Input` отключает вибрацию, если окно игры потеряло фокус (при Alt-Tab курки также безопасно замолкают).
- **Режим Xbox 360 (`XInput`):** контроллеры, определяющиеся как Xbox 360 (например, GameSir G7 Pro на `1000 Hz`, `VID=3537, PID=100A`), не поддерживают каналы Impulse Triggers в Windows.
- **Привязка к билду:** смещение слота эффектов (`0x065F1CF0`) рассчитано на `game_scarlett_master.exe` билд `1.0.2.1` (COFF timestamp `0x6AF783D4`, image size `0x0B06C200`).

## Проверенные контроллеры и подключения

- **GameSir G7 Pro (`VID=3537, PID=1004`, режим `250 Hz` GIP):** подтверждено как в автономном тесте `impulse-vi-trigger-test.exe` (`Windows.Gaming.Input`), так и в реальной игре в **VODKA `0.9.1`** (`game_scarlett_master.exe` `1.0.2.1`, эффекты `MultiFeedback` для `L2`/`R2` и `Weapon` для `R2`). В режиме `1000 Hz` (`VID=3537, PID=100A`, эмуляция Xbox 360) вибрация курков в Windows недоступна.

## Лицензия

Проект распространяется под лицензией [MIT](LICENSE).
