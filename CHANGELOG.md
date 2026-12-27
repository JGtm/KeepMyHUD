# Changelog

## Unreleased

- Add an optional section for Native Settings, so the KeepMyHUD options can appear in the game's own settings menu.
- Accept None for MenuKey and ToggleKey. MenuKey=None turns off the KeepMyHUD menu only.
- Add the optional ConfigFolder setting, to use the KeepMyHUD.ini of another folder.
- Keep external INI changes when another setting is saved from the KeepMyHUD menu.
- Read an INI that was locked at startup as soon as it is available, and never replace it with default settings.
- Existing INI files and default shortcuts are unchanged.

## 1.1.0

### Settings and input

- Navigate settings with the keyboard or controller. The selected row stays highlighted. Mouse navigation and the private runner hook have been removed. Mouse movement can still turn the game camera.
- Respect other menus that use ViceHook input ownership. KeepMyHUD releases its priority on close, focus loss or interruption and discards queued actions when another menu takes over.
- Keep Ctrl+F8 working when the menu is unavailable and retry reading an INI that was temporarily locked.

### Startup and compatibility

- Request the ready message and current shortcuts even when the overlay draws directly into the game. Shorten long bindings and omit unavailable shortcuts.
- Check ViceHook features at script startup when the provider supports it. Log the SDK version and build without classifying versions as reviewed or unreviewed.
- Guard against repeated script initialization. Keep game profile, memory, signature and hook checks in place.

### Validation

- Passed all 42 automated tests. The development build passed 30 in-game checks.
- The final 1.1.0 DLL passed all seven smoke checks on VODKA Continued 1.1.1 with VISE 1.0.1 and the ViceHook 0.34.0 bridge. The logs confirmed both startup notifications and managed input ownership. No SDK version warning appeared.

### Updating

Exit the game and replace only KeepMyHUD.dll. Keep your existing KeepMyHUD.ini. The configuration format and default shortcuts are unchanged.

## 1.0.2

- Removed the fixed ViceHook SDK version restriction. Unknown versions produced a diagnostic warning while required exports and game checks remained mandatory.

## What's new in 1.0.1

### Added

- Support for ViceHook 0.9.1.
- Keyboard and controller navigation for the settings menu.
- Automatic navigation fallback when mouse capture is unavailable.
- Visual highlighting of the selected menu item.

### Improved

- Runner-independent settings menu architecture.
- More flexible ViceHook SDK compatibility checks.
- Improved input handling and input release when closing the menu.
- Better resilience of keyboard-based settings to runner updates; no blanket compatibility guarantee.

### Fixed

- Initialization failure with ViceHook 0.9.1.
- Settings menu becoming unavailable solely because the runner mouse backend is unsupported.

### Menu controls

| Keyboard | Controller | Action |
|---|---|---|
| Up / Down | D-pad Up / Down | Select item |
| Left / Right | D-pad Left / Right | Change setting |
| Enter | A | Confirm |
| Escape | B | Back / Close |

### Compatibility

- Successfully tested with ViceHook 0.9.1; initialization also confirmed with 0.6.1.
- Keyboard navigation successfully verified in-game, including operation with mouse=false.
- Controller navigation implemented but not additionally verified in-game.
- Menu navigation is no longer tied to a specific runner version; SDK/input/game checks still apply.
- Mouse navigation remains available only on verified input backends. No universal mouse-axis suppression.
- Later 0.9.x patches are admitted with an unreviewed-version warning; other SDK families remain restricted.
- ViceHook 0.9.0 is source/ABI-reviewed, without a separate practical confirmation.
- All 34 automated tests passed.

### Updating

Exit the game and replace only `KeepMyHUD.dll`. Keep your existing `KeepMyHUD.ini` to preserve your personal settings.

Thanks for the compatibility reports!

## 1.0.0

- First release package with five independently configurable original HUD elements.
- In-game settings, key binding capture, reset defaults, automatic saving and external INI live reload.
- Verified VODKA 0.6.3 NativeAim mouse isolation, capture/drain lifecycle and focus-safe input release.
- Early ready messages using two stock ViceHook notifications and current configured hotkeys.
- Quiet default logging; optional aggregated support diagnostics with Debug=true. Unexpected automatic closures and actual errors remain logged.
- Skip diagnostic counter updates and diagnostic-only rule classification when Debug=false. Avoid unchanged HUD publication and temporary heap buffers for menu text.
- Retain original HUD rules, animation/value updates, Parent/Hard-Hide priorities, compatibility checks and existing synchronization.

Tested reference: game 1.0.2.1 / 1794606036, VODKA 0.6.3, ViceHook 0.6.1, NativeAim. Version 1.0.0 passed final practical acceptance. No new runner port or broader version guarantee.
