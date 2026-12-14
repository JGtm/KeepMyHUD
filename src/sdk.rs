//! Reviewed legacy SDKs and a bounded provisional patch family, not a global >= gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Reviewed,
    UnreviewedPatch,
    Unsupported,
}
pub const fn classify(version: u32) -> Compatibility {
    match version {
        0x302 | 0x601 | 0x900 | 0x901 => Compatibility::Reviewed,
        // Published 0x00MMpp encoding: only patches of the inspected 0.9 family.
        // A patch number is an expectation of continuity, not an ABI attestation.
        0x902..=0x9ff => Compatibility::UnreviewedPatch,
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
    fn patch_family_is_bounded_and_not_claimed_reviewed() {
        for version in [0x902, 0x910, 0x9ff] {
            assert_eq!(classify(version), Compatibility::UnreviewedPatch);
        }
        for version in [
            0,
            0x301,
            0x303,
            0x600,
            0x602,
            0x700,
            0x8ff,
            0xa00,
            0x10000,
            0x10901,
            u32::MAX,
        ] {
            assert_eq!(classify(version), Compatibility::Unsupported);
        }
    }
}
