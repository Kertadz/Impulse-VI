# Вибрация Xbox и GameSir в VODKA 0.9.2

Дополнительный плагин для оригинальной VODKA 0.9.2 x64. Работает независимо от Impulse VI. Установи `xbox-grips-092.asi` в папку `mods` рядом с `vodka.exe`, включи загрузку нативных модов и перезапусти игру. В Tequila и Continued он не нужен.

## Как работает

В [VODKA 0.9.2](https://git.gtahub.st/ClemEsBot1/vodka-continued/src/tag/v0.9.2/crates/larp-hle/src/modules/gameinput/haptics.rs) микшер DualSense заменяет уровень Haptics_XBOX_Gain на Haptics_PS5_Gain даже в режиме ожидания. [Continued](https://git.gtahub.st/ClemEsBot1/vodka-continued/src/commit/97886f9d3d1d0547b69094976426f62dee378090/crates/larp-hle/src/modules/gameinput/haptics.rs) проверяет наличие DualSense при запуске.

Этот вариант рассчитан на игру с Xbox-совместимым контроллером. При загрузке мода в проверенной сборке `vodka.exe` он задаёт `LARP_DS_HAPTICS=0` в окружении процесса до инициализации микшера. VODKA пропускает замену уровня и сохраняет исходную вибрацию Xbox. Плагин не посылает команды моторам. За эффекты курков по-прежнему отвечает Impulse VI, если он установлен.

**Ограничение.** Микшер DualSense отключён на весь сеанс, в том числе при подключении DualSense после старта. Перед игрой с DualSense закрой игру и переименуй плагин в `xbox-grips-092.asi.off`. Это также способ отката. Файлы настроек и профиль GameSir не изменяются.

## Проверка

В журнале запуска VODKA найди загрузку `xbox-grips-092`. После неё в том же запуске не должно быть строки `haptics: gain: as on the PS5`. Отдельное сообщение `PS5 rumble: ... while a PlayStation pad is connected` относится к другому механизму. Сравни одну и ту же дорогу и столкновение при одинаковых игровых настройках.

Для сборки и проверки в PowerShell с GCC MinGW-w64 x64 из этой папки выполни

```powershell
gcc -std=c11 -Wall -Wextra -Werror -Os -shared -nostdlib '-Wl,--entry,DllMain,--no-insert-timestamp' -s xbox-grips.c -lkernel32 -o xbox-grips-092.asi
gcc -std=c11 -Wall -Wextra -Werror -Os -municode check.c -o check.exe
.\check.exe .\vodka.exe .\vodka-continued.exe .\tequila.exe .\xbox-grips-092.asi
```

Для трёх EXE подставь пути к своим сборкам. Проверка читает только их заголовки, загружает плагин в тестовый процесс и проверяет выбор сборки и флаги. Она не запускает игру и не измеряет вибрацию.
