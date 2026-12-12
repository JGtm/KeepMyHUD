//! The known resource variant. Positive wishes are separate per target.
#[repr(usize)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Component {
    #[default]
    Cash,
    Bank,
    StatusParent,
    Health,
    Stamina,
    Focus,
}
pub const ALL: [Component; 6] = [
    Component::Cash,
    Component::Bank,
    Component::StatusParent,
    Component::Health,
    Component::Stamina,
    Component::Focus,
];

#[derive(Clone, Copy)]
pub struct Rule {
    pub target: u32,
    pub vtable: usize,
    pub children: u16,
    pub direct_context: u32,
}
#[derive(Clone, Copy)]
pub struct Spec {
    pub slot: u32,
    pub show: usize,
    pub rules: &'static [Rule],
    pub contexts: [usize; 2],
}
const fn or(target: u32, children: u16) -> Rule {
    Rule {
        target,
        vtable: 0x61b0e60,
        children,
        direct_context: 0,
    }
}
const fn cached_or(children: u16) -> Rule {
    Rule {
        target: 4,
        vtable: 0x61b0eb0,
        children,
        direct_context: 0,
    }
}
const CASH: [Rule; 1] = [or(4, 14)];
const BANK: [Rule; 2] = [or(2, 1), or(4, 13)];
// Probe 0.0.5: 32 live Hide children (serialized resource contains 33).
// Show's cached-OR count 11 is static; a different live shape fails closed.
const PARENT: [Rule; 2] = [or(2, 32), cached_or(11)];
const HEALTH: [Rule; 2] = [or(2, 5), or(4, 10)];
const STAMINA: [Rule; 3] = [or(2, 3), or(8, 2), or(4, 11)];
const FOCUS: [Rule; 3] = [
    or(2, 6),
    Rule {
        target: 8,
        vtable: 0x61a71e0,
        children: 0,
        direct_context: 2940582067,
    },
    or(4, 9),
];
impl Component {
    pub fn from_slot(slot: u32) -> Option<Self> {
        ALL.into_iter().find(|c| c.spec().slot == slot)
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cash => "Cash",
            Self::Bank => "Bank",
            Self::StatusParent => "StatusParent",
            Self::Health => "Health",
            Self::Stamina => "Stamina",
            Self::Focus => "Focus",
        }
    }
    pub const fn spec(self) -> Spec {
        match self {
            Self::Cash => Spec {
                slot: 5,
                show: 0,
                rules: &CASH,
                contexts: [6, 7],
            },
            Self::Bank => Spec {
                slot: 7,
                show: 1,
                rules: &BANK,
                contexts: [5, 6],
            },
            Self::StatusParent => Spec {
                slot: 59,
                show: 1,
                rules: &PARENT,
                contexts: [3, 4],
            },
            Self::Health => Spec {
                slot: 62,
                show: 1,
                rules: &HEALTH,
                contexts: [3, 4],
            },
            Self::Stamina => Spec {
                slot: 63,
                show: 2,
                rules: &STAMINA,
                contexts: [3, 4],
            },
            Self::Focus => Spec {
                slot: 60,
                show: 2,
                rules: &FOCUS,
                contexts: [4, 5],
            },
        }
    }
    pub fn requested(self, stamp: u64) -> bool {
        // A single atomic word binds enable, disabled-element bits and generation.
        let mask = if stamp & 1 != 0 {
            (!(stamp >> 1) & 31) as u32
        } else {
            0
        };
        match self {
            Self::Cash => mask & 1 != 0,
            Self::Bank => mask & 2 != 0,
            Self::Health => mask & 4 != 0,
            Self::Stamina => mask & 8 != 0,
            Self::Focus => mask & 16 != 0,
            Self::StatusParent => mask & 0b1_1100 != 0,
        }
    }
}
