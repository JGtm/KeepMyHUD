# Changelog

## 1.0.0

- First release package with five independently configurable original HUD elements.
- In-game settings, key binding capture, reset defaults, automatic saving and external INI live reload.
- Verified VODKA 0.6.3 NativeAim mouse isolation, capture/drain lifecycle and focus-safe input release.
- Early ready messages using two stock ViceHook notifications and current configured hotkeys.
- Quiet default logging; optional aggregated support diagnostics with Debug=true. Unexpected automatic closures and actual errors remain logged.
- Skip diagnostic counter updates and diagnostic-only rule classification when Debug=false. Avoid unchanged HUD publication and temporary heap buffers for menu text.
- Retain original HUD rules, animation/value updates, Parent/Hard-Hide priorities, compatibility checks and existing synchronization.

Tested reference: game 1.0.2.1 / 1794606036, VODKA 0.6.3, ViceHook 0.6.1, NativeAim. Version 1.0.0 passed final practical acceptance. No new runner port or broader version guarantee.
