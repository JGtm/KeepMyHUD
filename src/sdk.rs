//! Reviewed SDKs, plus every later one: ViceHook never removes or changes a published export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Reviewed,
    Unreviewed,
    Unsupported,
}
pub const fn classify(version: u32) -> Compatibility {
    match version {
        0x302 | 0x601 | 0x900 | 0x901 => Compatibility::Reviewed,
        // Encoding: 0xMMmmpp. ViceHook's main.h asks plugins not to refuse newer versions, and its
        // STABILITY.md keeps published exports unchanged. Required exports are still resolved one by one.
        0x902.. => Compatibility::Unreviewed,
        _ => Compatibility::Unsupported,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_legacy_and_new_sdks() {
        for version in [0x302, 0x601, 0x900, 0x901] {
            assert_eq!(classify(version), Compatibility::Reviewed);
        }
    }
    #[test]
    fn later_sdks_are_accepted_but_not_claimed_reviewed() {
        // 0x1400: bridge of VISE 0.9.7. 0x1e00: bridge of VISE 0.9.8. 0x1f00: ViceHook 0.31.0.
        for version in [0x902, 0x9ff, 0xa00, 0x1400, 0x1e00, 0x1f00, 0x10000] {
            assert_eq!(classify(version), Compatibility::Unreviewed);
        }
    }
    #[test]
    fn unreviewed_older_sdks_stay_unsupported() {
        for version in [0, 0x301, 0x303, 0x600, 0x602, 0x700, 0x8ff] {
            assert_eq!(classify(version), Compatibility::Unsupported);
        }
    }
}
