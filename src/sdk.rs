//! SDK version classification for diagnostics only.
//! Export availability and runtime validation determine initialization.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Reviewed,
    Unreviewed,
}

pub const fn classify(version: u32) -> Compatibility {
    match version {
        0x302 | 0x601 | 0x900 | 0x901 => Compatibility::Reviewed,
        _ => Compatibility::Unreviewed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviewed_sdk_versions() {
        for version in [0x302, 0x601, 0x900, 0x901] {
            assert_eq!(classify(version), Compatibility::Reviewed);
        }
    }

    #[test]
    fn unknown_versions_are_diagnostic_only() {
        for version in [
            0,
            0x301,
            0x700,
            0x902,
            0x9ff,
            0xa00,
            0x1e00,
            0x2000,
            0x10000,
            u32::MAX,
        ] {
            assert_eq!(classify(version), Compatibility::Unreviewed);
        }
    }
}
