use crate::schema::{ALL, Component};
use std::sync::atomic::{AtomicU64, Ordering};

#[repr(usize)]
#[derive(Clone, Copy, Debug)]
pub enum Count {
    Node,
    Scoped,
    RuleEvaluation,
    ShowEvaluation,
    OriginalTrue,
    Override,
    NonShow,
    HardHideTrue,
    EpochChanged,
    ReadFailure,
    Binding,
    Shape,
    Type,
    Context,
    WrongPredicate,
    Reentry,
    Changed,
}
const N: usize = 17;
static COUNTS: [[AtomicU64; N]; 6] = [const { [const { AtomicU64::new(0) }; N] }; 6];
static OTHER: AtomicU64 = AtomicU64::new(0);
static UNKNOWN_READ: AtomicU64 = AtomicU64::new(0);
pub fn count(component: Component, c: Count) {
    if !crate::menu::DEBUG.load(Ordering::Relaxed) {
        return;
    }
    COUNTS[component as usize][c as usize].fetch_add(1, Ordering::Relaxed);
}
pub fn other(read_failed: bool) {
    if !crate::menu::DEBUG.load(Ordering::Relaxed) {
        return;
    }
    if read_failed {
        UNKNOWN_READ.fetch_add(1, Ordering::Relaxed);
    } else {
        OTHER.fetch_add(1, Ordering::Relaxed);
    }
}
pub fn summary() {
    crate::log(&format!(
        "HUD cumulative other_node={} unclassified_read_failure={}; independent atomic counters, no frame coverage",
        OTHER.load(Ordering::Relaxed),
        UNKNOWN_READ.load(Ordering::Relaxed)
    ));
    for component in ALL {
        let c = COUNTS[component as usize]
            .each_ref()
            .map(|v| v.load(Ordering::Relaxed));
        crate::log(&format!(
            "{} cumulative node={} scoped={} rule_evaluations={} show_evaluations={} original_true={} overrides={} non_show={} hard_hide_true={} rejected_epoch={} read_failure={} binding={} shape={} type={} context={} wrong_predicate={} reentry={} changed={}",
            component.name(),
            c[0],
            c[1],
            c[2],
            c[3],
            c[4],
            c[5],
            c[6],
            c[7],
            c[8],
            c[9],
            c[10],
            c[11],
            c[12],
            c[13],
            c[14],
            c[15],
            c[16]
        ));
    }
}
