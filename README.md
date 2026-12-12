# KeepMyHUD 1.0.0

Keep GTA VI's original health, stamina, focus, bank balance and cash indicators visible. Configure each separately. Original values, animations and higher-priority HUD suppression remain in control. No replacement HUD or input simulation.

## Features

- Five independent HUD options, in-game settings and configurable hotkeys.
- Key binding capture, reset defaults, automatic saving and external INI live reload.
- Menu mouse with camera isolation and clean input release.
- Two early ready notifications using the current shortcuts.
- Compatibility with unchanged BetterMoneyTransfer in the tested environment.

## Requirements and compatibility

Windows x64. Install VODKA and stock ViceHook separately. The fully tested reference combination is **VODKA 0.6.3, ViceHook 0.6.1, NativeAim, Xbox Series game version 1.0.2.1 / build 1794606036**.

The HUD requires the exact supported game build, original signatures and runtime UI shape. Unknown builds or conflicts leave affected functionality inactive. The SDK allowlist also recognizes ViceHook 0.3.2; the complete current menu/mouse combination is only practically confirmed with 0.6.1. No broader compatibility is promised.

Menu input requires the exact verified VODKA 0.6.3 binary and NativeAim raw-mouse path. Legacy NativeAim=0, sustained positional Right-Stick input, unknown raw recipients and other runner builds decline capture conservatively. **If only the menu backend is unsupported, the HUD and INI remain usable when their own checks pass.** Runner settings are never changed. No VISE integration.

## Installation

1. Exit the game completely.
2. Install the required VODKA and stock ViceHook versions using their instructions.
3. Extract KeepMyHUD.dll and KeepMyHUD.ini into VODKA's mods directory, beside ViceHook.dll.
4. Start the game. Ready messages show the current shortcuts; settings become available during suitable gameplay.

Keep one KeepMyHUD DLL only. Remove older KeepMyHUD-Probe DLLs. Do not hot-reload: hooks and module are retained until process exit.

## Updating

Exit the game, replace KeepMyHUD.dll and **keep your personal KeepMyHUD.ini**. Its format is unchanged. The included sample is for new installations. Restart the game.

## Controls and settings

| Default shortcut | Action |
|---|---|
| Ctrl+F7 | Open/close settings |
| Ctrl+F8 | Toggle HUD persistence for this session |
| Escape | Cancel key capture, otherwise close settings |

Click options to apply and save immediately. Click a binding, then press a supported combination; Escape cancels. Reset defaults restores the shipped configuration. Startup and all five HUD options default ON; Debug defaults OFF. The session toggle does not rewrite the startup preference.

Capture has a short acquisition and close-drain period. Focus loss, unsuitable gameplay or controller takeover closes settings and releases input. The world continues while settings are open. Original Parent/Hard-Hide priorities can still hide an element.

## INI configuration

KeepMyHUD.ini sits beside the DLL. External edits reload approximately once per second.

```ini
[General]
EnabledAtStartup=true
MenuKey=Ctrl+F7
ToggleKey=Ctrl+F8

[HUD]
Health=true
Stamina=true
Focus=true
BankBalance=true
Cash=true

[Logging]
Debug=false
```

Hotkeys accept Ctrl/Shift/Alt plus one letter, digit, F1-F24, Space, Home, End, PageUp, PageDown or Delete, subject to reserved-key checks. Bindings must differ. Escape, Insert, Windows shortcuts and conflicting BetterMoneyTransfer ATM editing combinations are rejected. Invalid booleans are disabled; invalid bindings retain valid defaults, with a log warning.

## Uninstallation

Exit the game, remove KeepMyHUD.dll and optionally its INI/log. Keep ViceHook and BetterMoneyTransfer files.

## Troubleshooting and known limitations

- Read KeepMyHUD.log beside the DLL for initialization, unsupported versions, conflicts, save errors or unexpected closures.
- Unsupported menu backend: use the INI. Do not copy private addresses to another runner or change settings on guesswork.
- A conflicting window procedure or unavailable gameplay context can prevent settings opening.
- Save failures: check directory permissions and a possible stale KeepMyHUD.ini.tmp. Back up files before removing a stale temporary file with the game closed.
- Other mods may reserve the same shortcuts. Choose distinct supported bindings.
- For support, set Debug=true, reproduce briefly, and supply full KeepMyHUD and ViceHook logs. Debug records aggregates/transitions, never continuous frame/packet logs. Counters cover debug-enabled intervals, not complete frame coverage. Return Debug to false afterward.
- FrameWarp was inactive in the latest confirmed capture samples. No additional active-FrameWarp testing or unverified input support is claimed.
- Single-player use. No game values, reveal timers, camera angles or runner settings are modified.

## Validation

Version 1.0.0 passed its final practical acceptance test in the confirmed environment above: loading notifications, all five HUD indicators, repeated settings changes, camera isolation, clean input return, HUD toggling and coexistence with BetterMoneyTransfer.

## License and credits

MIT, copyright 2026 neocromicon; see LICENSE. MinHook v1.3.3 is statically linked. ViceHook supplies plugin/drawing/input APIs; VODKA supplies the runner. BetterMoneyTransfer was a technical compatibility reference. Neither runtime nor other mods are bundled. Full notices are in THIRD-PARTY-NOTICES.md.

Unofficial independent project, not affiliated with Rockstar Games or Take-Two Interactive.

## Building from source

Requirements:

- Windows x64
- Git
- Rust (MSVC toolchain)
- Visual Studio 2022 Build Tools with C++ support
- CMake

Run the following commands in PowerShell from the repository root:

```powershell
rustup target add x86_64-pc-windows-msvc
git clone https://github.com/TsudaKageyu/minhook.git _build/minhook-src
git -C _build/minhook-src checkout --detach 9fbd087432700d73fc571118d6a9697a36443d88
powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
```

The compiled DLL and configuration files will be available in `dist/`.

Precompiled releases are available on the GitHub Releases page.

