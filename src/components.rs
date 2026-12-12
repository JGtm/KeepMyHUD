//! Local positive inputs to exact original component Show predicates.
//! No engine writes/getter calls, retained pointer cache, mutex or tree scan.
use crate::schema::Component;
use crate::{
    BASE, FEATURE, ORIGINALS,
    stats::{self, Count},
};
use std::cell::Cell;
use std::sync::atomic::Ordering;

trait Reader {
    fn bytes<const N: usize>(&self, address: usize) -> Option<[u8; N]>;
    fn u16(&self, address: usize) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(address)?))
    }
    fn u32(&self, address: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(address)?))
    }
    fn ptr(&self, address: usize) -> Option<usize> {
        Some(u64::from_le_bytes(self.bytes(address)?) as usize)
    }
}
struct Process;
impl Reader for Process {
    fn bytes<const N: usize>(&self, address: usize) -> Option<[u8; N]> {
        let mut b = [0; N];
        crate::read_bytes(address, &mut b)?;
        Some(b)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RuleBinding {
    entry: usize,
    predicate: usize,
    children: usize,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Binding {
    component: Component,
    all_rules: [RuleBinding; 3],
    status_children: [usize; 4],
    manager: usize,
    node: usize,
    rules: usize,
    rule: usize,
    predicate: usize,
    children: usize,
    first: usize,
    second: usize,
    requests: usize,
    table: usize,
    first_index: u32,
    second_index: u32,
}
#[derive(Clone, Copy, Default)]
struct Scope {
    binding: Binding,
    context: usize,
    stamp: u64,
}
thread_local! {
    static SCOPE:Cell<Scope>=Cell::new(Scope::default());
    static IN_RULE:Cell<bool>=const {Cell::new(false)};
}
struct Restore(Scope);
impl Drop for Restore {
    fn drop(&mut self) {
        SCOPE.with(|v| v.set(self.0));
    }
}
fn enter(scope: Scope) -> Restore {
    Restore(SCOPE.with(|v| v.replace(scope)))
}
struct RuleGuard;
impl Drop for RuleGuard {
    fn drop(&mut self) {
        IN_RULE.with(|v| v.set(false));
    }
}
fn take_rule() -> Option<RuleGuard> {
    IN_RULE.with(|v| {
        if v.replace(true) {
            None
        } else {
            Some(RuleGuard)
        }
    })
}

fn capture<R: Reader>(r: &R, base: usize, node: usize) -> Result<Binding, Count> {
    let read = Count::ReadFailure;
    let prefix = r.bytes::<32>(node).ok_or(read)?;
    let u32at = |o: usize| u32::from_le_bytes(prefix[o..o + 4].try_into().unwrap());
    let component = Component::from_slot(u32at(0xc)).ok_or(Count::Shape)?;
    let spec = component.spec();
    let manager = r.ptr(base + 0x78aeed0).ok_or(read)?;
    if manager == 0 || r.ptr(manager + 0x20 + spec.slot as usize * 8) != Some(node) {
        return Err(Count::Binding);
    }
    let rules = u64::from_le_bytes(prefix[0x10..0x18].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(prefix[0x18..0x1a].try_into().unwrap());
    if u32at(8) != 8 || usize::from(count) != spec.rules.len() || rules == 0 {
        return Err(Count::Shape);
    }
    let mut all_rules = [RuleBinding::default(); 3];
    for (i, wanted) in spec.rules.iter().enumerate() {
        let entry = r.ptr(rules + i * 8).ok_or(read)?;
        if entry == 0 || r.u32(entry) != Some(wanted.target) {
            return Err(Count::Shape);
        }
        let predicate = r.ptr(entry + 8).ok_or(read)?;
        if predicate == 0 || r.ptr(predicate) != Some(base + wanted.vtable) {
            return Err(Count::Type);
        }
        let children = if wanted.children != 0 {
            if r.u16(predicate + 0x10) != Some(wanted.children) {
                return Err(Count::Shape);
            }
            let children = r.ptr(predicate + 8).ok_or(read)?;
            if children == 0 {
                return Err(Count::Shape);
            }
            children
        } else {
            if r.u32(predicate + 8) != Some(wanted.direct_context) {
                return Err(Count::Context);
            }
            0
        };
        all_rules[i] = RuleBinding {
            entry,
            predicate,
            children,
        };
    }
    let mut status_children = [0; 4];
    if component == Component::StatusParent {
        if r.u16(node + 0x28) != Some(4) {
            return Err(Count::Shape);
        }
        let list = r.ptr(node + 0x20).ok_or(read)?;
        if list == 0 {
            return Err(Count::Shape);
        }
        for (i, slot) in [62usize, 64, 63, 60].into_iter().enumerate() {
            let child = r.ptr(list + i * 8).ok_or(read)?;
            if child == 0
                || r.u32(child + 0xc) != Some(slot as u32)
                || r.ptr(manager + 0x20 + slot * 8) != Some(child)
            {
                return Err(Count::Binding);
            }
            status_children[i] = child;
        }
    }
    let RuleBinding {
        entry: rule,
        predicate,
        children,
    } = all_rules[spec.show];
    // Only the two known direct Show contexts, no full subtree scan. The cached
    // OR's mutable last-successful-child field (+18) is deliberately untouched.
    let first = r.ptr(children + spec.contexts[0] * 8).ok_or(read)?;
    let second = r.ptr(children + spec.contexts[1] * 8).ok_or(read)?;
    let requests = r.ptr(base + 0xa02d008).ok_or(read)?;
    if requests == 0 {
        return Err(Count::Context);
    }
    let table = r.ptr(requests + 8).ok_or(read)?;
    let total = r.u16(requests + 0x10).ok_or(read)?;
    if table == 0 {
        return Err(Count::Context);
    }
    let mut indices = [0u32; 2];
    for (i, (object, hash)) in [(first, 0x1e98871du32), (second, 0xa2299e97)]
        .into_iter()
        .enumerate()
    {
        if object == 0 || r.ptr(object) != Some(base + 0x61a7140) {
            return Err(Count::Type);
        }
        if r.u32(object + 8) != Some(hash) {
            return Err(Count::Context);
        }
        let index = r.u32(object + 0xc).ok_or(read)?;
        if index >= u32::from(total) || r.u32(table + index as usize * 8) != Some(hash) {
            return Err(Count::Context);
        }
        indices[i] = index;
    }
    Ok(Binding {
        component,
        all_rules,
        status_children,
        manager,
        node,
        rules,
        rule,
        predicate,
        children,
        first,
        second,
        requests,
        table,
        first_index: indices[0],
        second_index: indices[1],
    })
}

fn admitted(scope: Scope, current: u64, predicate: usize, context: usize) -> Result<(), Count> {
    if scope.stamp & 1 == 0 || current != scope.stamp {
        return Err(Count::EpochChanged);
    }
    if scope.binding.predicate != predicate {
        return Err(Count::WrongPredicate);
    }
    if scope.context != context {
        return Err(Count::Context);
    }
    Ok(())
}
fn add_show(original: usize) -> usize {
    (original & !0xff) | 1
}

pub unsafe extern "system" fn evaluate(node: usize, context: usize) -> usize {
    let original: unsafe extern "system" fn(usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINALS[0].load(Ordering::Acquire)) };
    let stamp = FEATURE.load(Ordering::Acquire);
    let mut scope = Scope::default();
    if stamp & 1 != 0 {
        let slot = Process.u32(node + 0xc);
        if let Some(component) = slot
            .and_then(Component::from_slot)
            .filter(|c| c.requested(stamp))
        {
            stats::count(component, Count::Node);
            if SCOPE.with(|v| v.get().stamp) != 0 || IN_RULE.with(Cell::get) {
                stats::count(component, Count::Reentry);
            } else {
                match capture(&Process, BASE.load(Ordering::Acquire), node) {
                    Ok(binding) => {
                        scope = Scope {
                            binding,
                            context,
                            stamp,
                        };
                        stats::count(component, Count::Scoped);
                    }
                    Err(reason) => stats::count(component, reason),
                }
            }
        } else {
            stats::other(slot.is_none());
        }
    }
    // Unsupported nested nodes shadow an outer component scope. No address survives
    // this original engine invocation; all actual overrides revalidate it.
    let _guard = enter(scope);
    unsafe { original(node, context) }
}

pub unsafe extern "system" fn rule(predicate: usize, context: usize) -> usize {
    let original: unsafe extern "system" fn(usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINALS[1].load(Ordering::Acquire)) };
    let scope = SCOPE.with(Cell::get);
    let component = scope.binding.component;
    if scope.stamp == 0 {
        return unsafe { original(predicate, context) };
    }
    let Some(_guard) = take_rule() else {
        stats::count(component, Count::Reentry);
        return unsafe { original(predicate, context) };
    };
    // Original evaluation always runs first, exactly once, with its real context.
    let result = unsafe { original(predicate, context) };
    stats::count(component, Count::RuleEvaluation);
    if predicate != scope.binding.predicate {
        // This classification serves diagnostics only; original result is final.
        if !crate::menu::DEBUG.load(Ordering::Relaxed) {
            return result;
        }
        if let Some(index) = scope
            .binding
            .all_rules
            .iter()
            .position(|v| v.predicate == predicate && predicate != 0)
        {
            stats::count(component, Count::NonShow);
            if result & 0xff != 0 && component.spec().rules[index].target & 0xa != 0 {
                stats::count(component, Count::HardHideTrue);
            }
        } else {
            stats::count(component, Count::WrongPredicate);
        }
        return result;
    }
    stats::count(component, Count::ShowEvaluation);
    if result & 0xff != 0 {
        stats::count(component, Count::OriginalTrue);
        return result;
    }
    if let Err(reason) = admitted(scope, FEATURE.load(Ordering::Acquire), predicate, context) {
        stats::count(component, reason);
        return result;
    }
    match capture(&Process, BASE.load(Ordering::Acquire), scope.binding.node) {
        Ok(live) if live == scope.binding => {}
        Ok(_) => {
            stats::count(component, Count::Changed);
            return result;
        }
        Err(reason) => {
            stats::count(component, reason);
            return result;
        }
    }
    // This atomic load is the admission point. OFF/ON ABA invalidates the scope.
    // A call admitted just before OFF may finish; next normal eval is original.
    if FEATURE.load(Ordering::Acquire) != scope.stamp || !component.requested(scope.stamp) {
        stats::count(component, Count::EpochChanged);
        return result;
    }
    stats::count(component, Count::Override);
    add_show(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    struct Ram(BTreeMap<usize, u8>);
    impl Reader for Ram {
        fn bytes<const N: usize>(&self, a: usize) -> Option<[u8; N]> {
            let mut out = [0; N];
            for (i, v) in out.iter_mut().enumerate() {
                *v = *self.0.get(&(a + i))?;
            }
            Some(out)
        }
    }
    impl Ram {
        fn set(&mut self, a: usize, b: &[u8]) {
            for (i, v) in b.iter().enumerate() {
                self.0.insert(a + i, *v);
            }
        }
        fn write_ptr(&mut self, a: usize, v: usize) {
            self.set(a, &(v as u64).to_le_bytes());
        }
        fn word(&mut self, a: usize, v: u32) {
            self.set(a, &v.to_le_bytes());
        }
    }
    const BASE_TEST: usize = 0x100000;
    const NODE: usize = 0x300000;
    fn fixture() -> Ram {
        let mut m = Ram(BTreeMap::new());
        m.write_ptr(BASE_TEST + 0x78aeed0, 0x200000);
        m.write_ptr(0x200000 + 0x20 + 5 * 8, NODE);
        m.set(NODE, &[0; 32]);
        m.word(NODE + 8, 8);
        m.word(NODE + 0xc, 5);
        m.write_ptr(NODE + 0x10, 0x400000);
        m.set(NODE + 0x18, &1u16.to_le_bytes());
        m.write_ptr(0x400000, 0x500000);
        m.word(0x500000, 4);
        m.write_ptr(0x500008, 0x600000);
        m.write_ptr(0x600000, BASE_TEST + 0x61b0e60);
        m.write_ptr(0x600008, 0x700000);
        m.set(0x600010, &14u16.to_le_bytes());
        m.write_ptr(0x700000 + 48, 0x800000);
        m.write_ptr(0x700000 + 56, 0x800010);
        for (addr, hash, index) in [(0x800000, 0x1e98871d, 39), (0x800010, 0xa2299e97, 42)] {
            m.write_ptr(addr, BASE_TEST + 0x61a7140);
            m.word(addr + 8, hash);
            m.word(addr + 0xc, index);
            m.word(0xa00000 + index as usize * 8, hash);
        }
        m.write_ptr(BASE_TEST + 0xa02d008, 0x900000);
        m.write_ptr(0x900008, 0xa00000);
        m.set(0x900010, &100u16.to_le_bytes());
        m
    }
    fn component_fixture(component: Component) -> Ram {
        let mut m = fixture();
        let spec = component.spec();
        m.word(NODE + 0xc, spec.slot);
        m.write_ptr(0x200000 + 0x20 + spec.slot as usize * 8, NODE);
        m.set(NODE + 0x18, &(spec.rules.len() as u16).to_le_bytes());
        for (i, wanted) in spec.rules.iter().enumerate() {
            let entry = 0x500000 + i * 32;
            let pred = 0x600000 + i * 64;
            let list = 0x700000 + i * 512;
            m.write_ptr(0x400000 + i * 8, entry);
            m.word(entry, wanted.target);
            m.write_ptr(entry + 8, pred);
            m.write_ptr(pred, BASE_TEST + wanted.vtable);
            if wanted.children == 0 {
                m.word(pred + 8, wanted.direct_context);
            } else {
                m.write_ptr(pred + 8, list);
                m.set(pred + 0x10, &wanted.children.to_le_bytes());
            }
            if i == spec.show {
                m.write_ptr(list + spec.contexts[0] * 8, 0x800000);
                m.write_ptr(list + spec.contexts[1] * 8, 0x800010);
            }
        }
        if component == Component::StatusParent {
            m.write_ptr(NODE + 0x20, 0x300300);
            m.set(NODE + 0x28, &4u16.to_le_bytes());
            for (i, slot) in [62usize, 64, 63, 60].into_iter().enumerate() {
                let child = 0x300400 + i * 64;
                m.write_ptr(0x300300 + i * 8, child);
                m.word(child + 0xc, slot as u32);
                m.write_ptr(0x200000 + 0x20 + slot * 8, child);
            }
        }
        m
    }
    #[test]
    fn all_components_bind_only_exact_rules_and_context_positions() {
        for component in crate::schema::ALL {
            let mut m = component_fixture(component);
            let binding = capture(&m, BASE_TEST, NODE).unwrap();
            assert_eq!(binding.component, component);
            assert!(component.requested(1));
            assert!(!component.requested(2));
            // Same-sized but different Show context never receives a wish.
            m.word(0x800008, 0xdeadbeef);
            assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Context)));
            let mut m = component_fixture(component);
            // Unknown negative-rule variant also blocks this entire component.
            m.write_ptr(0x600000, 0xdeadbeef);
            assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Type)));
        }
        assert_eq!(Component::from_slot(64), None);
        assert_eq!(Component::from_slot(87), None);
    }
    #[test]
    fn parent_cache_is_mutable_but_current_children_and_runtime_shape_are_bound() {
        let mut m = component_fixture(Component::StatusParent);
        let binding = capture(&m, BASE_TEST, NODE).unwrap();
        m.write_ptr(binding.predicate + 0x18, 0x12345678);
        assert_eq!(capture(&m, BASE_TEST, NODE).unwrap(), binding);
        m.write_ptr(0x200000 + 0x20 + 64 * 8, 0xdeadbeef);
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Binding)));
        let mut m = component_fixture(Component::StatusParent);
        m.set(0x600010, &33u16.to_le_bytes());
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Shape)));
    }
    #[test]
    fn dynamic_instance_and_index_binding_and_fail_closed_shape() {
        let mut m = fixture();
        let b = capture(&m, BASE_TEST, NODE).unwrap();
        assert_eq!(b.first_index, 39);
        m.word(0x80000c, 50);
        m.word(0xa00000 + 50 * 8, 0x1e98871d);
        let newer = capture(&m, BASE_TEST, NODE).unwrap();
        assert_eq!(newer.first_index, 50);
        assert_ne!(b, newer);
        m.word(NODE + 8, 2);
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Shape)));
    }
    #[test]
    fn mismatches_never_grant_and_new_active_node_is_required() {
        let mut m = fixture();
        m.write_ptr(0x200000 + 0x20 + 5 * 8, 0x300100);
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Binding)));
        let mut m = fixture();
        m.word(0x800008, 0xdeadbeef);
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Context)));
        let mut m = fixture();
        m.write_ptr(0x600000, BASE_TEST + 0x61b0cb0);
        assert!(matches!(capture(&m, BASE_TEST, NODE), Err(Count::Type)));
        let mut m = fixture();
        m.0.remove(&(NODE + 0x10));
        assert!(matches!(
            capture(&m, BASE_TEST, NODE),
            Err(Count::ReadFailure)
        ));
    }
    #[test]
    fn exact_scope_context_off_on_aba_and_byte_result() {
        let b = capture(&fixture(), BASE_TEST, NODE).unwrap();
        let s = Scope {
            binding: b,
            context: 123,
            stamp: 1,
        };
        assert!(admitted(s, 1, b.predicate, 123).is_ok());
        assert!(matches!(
            admitted(s, 2, b.predicate, 123),
            Err(Count::EpochChanged)
        ));
        assert!(matches!(
            admitted(s, 3, b.predicate, 123),
            Err(Count::EpochChanged)
        ));
        assert!(matches!(
            admitted(s, 1, b.predicate + 8, 123),
            Err(Count::WrongPredicate)
        ));
        assert!(matches!(
            admitted(s, 1, b.predicate, 124),
            Err(Count::Context)
        ));
        assert_eq!(add_show(0x123400), 0x123401);
    }
    #[test]
    fn nested_and_cross_thread_scopes_and_reentry_are_isolated() {
        let s = Scope {
            stamp: 1,
            ..Scope::default()
        };
        let _outer = enter(s);
        {
            let _empty = enter(Scope::default());
            assert_eq!(SCOPE.with(|v| v.get().stamp), 0);
        }
        assert_eq!(SCOPE.with(|v| v.get().stamp), 1);
        std::thread::spawn(|| assert_eq!(SCOPE.with(|v| v.get().stamp), 0))
            .join()
            .unwrap();
        {
            let _g = take_rule().unwrap();
            assert!(take_rule().is_none());
        }
        assert!(take_rule().is_some());
    }

    // Integration in this test process only: real MinHook trampolines, owned
    // sparse virtual memory and two synthetic native functions. No game loaded.
    #[test]
    fn real_hooks_preserve_originals_scope_and_off_with_owned_memory() {
        let _serial = crate::TEST_STATE.lock().unwrap();
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicU64, AtomicUsize};
        unsafe extern "system" {
            fn VirtualAlloc(
                address: *mut c_void,
                size: usize,
                allocation: u32,
                protection: u32,
            ) -> *mut c_void;
            fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
        }
        static RESULT: AtomicUsize = AtomicUsize::new(0x123400);
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        static TOGGLE: AtomicU64 = AtomicU64::new(0);
        static MULTI: AtomicUsize = AtomicUsize::new(0);
        static HARD_TARGET: AtomicUsize = AtomicUsize::new(0);
        #[inline(never)]
        unsafe extern "system" fn fake_rule(predicate: usize, _: usize) -> usize {
            CALLS.fetch_add(1, Ordering::Relaxed);
            let delta = TOGGLE.swap(0, Ordering::AcqRel);
            if delta != 0 {
                FEATURE.fetch_add(delta, Ordering::AcqRel);
            }
            if MULTI.load(Ordering::Acquire) != 0 {
                let target = unsafe { std::ptr::read_unaligned((predicate + 0x28) as *const u32) };
                if target as usize == HARD_TARGET.load(Ordering::Acquire) {
                    return 0x123401;
                }
            }
            RESULT.load(Ordering::Acquire)
        }
        #[inline(never)]
        unsafe extern "system" fn fake_node(node: usize, context: usize) -> usize {
            // Independent synthetic caller supplies its actual rule's predicate.
            let rules = unsafe { std::ptr::read_unaligned((node + 0x10) as *const usize) };
            let f: unsafe extern "system" fn(usize, usize) -> usize = unsafe {
                std::mem::transmute(std::hint::black_box(fake_rule as *const () as usize))
            };
            let count = unsafe { std::ptr::read_unaligned((node + 0x18) as *const u16) };
            for i in 0..usize::from(count) {
                let rule = unsafe { std::ptr::read_unaligned((rules + i * 8) as *const usize) };
                let predicate = unsafe { std::ptr::read_unaligned((rule + 8) as *const usize) };
                let result = unsafe { f(predicate, context) };
                if MULTI.load(Ordering::Acquire) == 0 {
                    return result;
                }
                if result & 0xff != 0 {
                    return unsafe { std::ptr::read_unaligned(rule as *const u32) } as usize;
                }
            }
            8
        }
        unsafe fn put<T: Copy>(a: usize, v: T) {
            unsafe {
                std::ptr::write_unaligned(a as *mut T, v);
            }
        }
        let image = unsafe { VirtualAlloc(std::ptr::null_mut(), 0xb06d000, 0x2000, 1) } as usize;
        assert_ne!(image, 0);
        for rva in [0x78aeed0usize, 0xa02d008] {
            let address = (image + rva) & !0xfff;
            assert_eq!(
                unsafe { VirtualAlloc(address as *mut _, 0x1000, 0x1000, 4) } as usize,
                address
            );
        }
        let mut blocks: Vec<Box<[u8; 4096]>> = (0..9).map(|_| Box::new([0; 4096])).collect();
        let ptrs: Vec<usize> = blocks.iter_mut().map(|b| b.as_mut_ptr() as usize).collect();
        let (manager, node, rules, rule, predicate, children, requests, table, conditions) = (
            ptrs[0], ptrs[1], ptrs[2], ptrs[3], ptrs[4], ptrs[5], ptrs[6], ptrs[7], ptrs[8],
        );
        unsafe {
            put(image + 0x78aeed0, manager);
            put(manager + 0x20 + 5 * 8, node);
            put(node + 8, 8u32);
            put(node + 0xc, 5u32);
            put(node + 0x10, rules);
            put(node + 0x18, 1u16);
            put(rules, rule);
            put(rule, 4u32);
            put(rule + 8, predicate);
            put(predicate, image + 0x61b0e60);
            put(predicate + 8, children);
            put(predicate + 0x10, 14u16);
            put(children + 48, conditions);
            put(children + 56, conditions + 16);
            put(image + 0xa02d008, requests);
            put(requests + 8, table);
            put(requests + 0x10, 100u16);
            for (off, hash, index) in [(0usize, 0x1e98871du32, 39u32), (16, 0xa2299e97, 42)] {
                put(conditions + off, image + 0x61a7140);
                put(conditions + off + 8, hash);
                put(conditions + off + 12, index);
                put(table + index as usize * 8, hash);
            }
        }
        BASE.store(image, Ordering::Release);
        FEATURE.store(0, Ordering::Release);
        assert!(capture(&Process, image, node).is_ok());
        let targets = [
            fake_node as *const () as usize,
            fake_rule as *const () as usize,
        ];
        let detours = [
            evaluate as *const () as usize,
            super::rule as *const () as usize,
        ];
        unsafe {
            assert_eq!(crate::MH_Initialize(), 0);
            for i in 0..2 {
                let mut trampoline = std::ptr::null_mut();
                assert_eq!(
                    crate::MH_CreateHook(targets[i] as _, detours[i] as _, &mut trampoline),
                    0
                );
                ORIGINALS[i].store(trampoline as usize, Ordering::Release);
                assert_eq!(crate::MH_QueueEnableHook(targets[i] as _), 0);
            }
            assert_eq!(crate::MH_ApplyQueued(), 0);
        }
        let invoke = |node, context| {
            let f: unsafe extern "system" fn(usize, usize) -> usize =
                unsafe { std::mem::transmute(std::hint::black_box(targets[0])) };
            unsafe { f(node, context) }
        };
        assert_eq!(invoke(node, 123), 0x123400); // default OFF, upper RAX retained
        FEATURE.store(1, Ordering::Release);
        assert_eq!(invoke(node, 123), 0x123401); // actual two-hook intervention
        RESULT.store(0x567801, Ordering::Release);
        assert_eq!(invoke(node, 123), 0x567801); // original true unchanged
        RESULT.store(0x123400, Ordering::Release);
        TOGGLE.store(1, Ordering::Release);
        assert_eq!(invoke(node, 123), 0x123400); // OFF inside original call
        FEATURE.store(65, Ordering::Release);
        TOGGLE.store(64, Ordering::Release);
        assert_eq!(invoke(node, 123), 0x123400); // OFF/ON ABA inside original
        assert_eq!(invoke(node, 123), 0x123401); // a new current epoch may grant
        unsafe {
            put(node + 0xc, 7u32);
        }
        assert_eq!(invoke(node, 123), 0x123400); // another slot never receives wish
        unsafe {
            put(node + 0xc, 5u32);
            put(rule, 2u32);
        }
        assert_eq!(invoke(node, 123), 0x123400); // a hard-hide-shaped rule rejected
        unsafe {
            put(rule, 4u32);
            put(manager + 0x20 + 5 * 8, 0usize);
        }
        assert_eq!(invoke(node, 123), 0x123400); // no current manager binding
        unsafe {
            put(manager + 0x20 + 5 * 8, node);
        }
        // A newly created active Cash node needs no saved address or old ticket.
        let replacement = node + 0x100;
        unsafe {
            std::ptr::copy_nonoverlapping(node as *const u8, replacement as *mut u8, 32);
            put(manager + 0x20 + 5 * 8, replacement);
        }
        assert_eq!(invoke(node, 123), 0x123400);
        assert_eq!(invoke(replacement, 123), 0x123401);
        FEATURE.store(128, Ordering::Release);
        assert_eq!(invoke(replacement, 123), 0x123400); // normal OFF restoration
        assert_eq!(CALLS.load(Ordering::Relaxed), 12);
        // Same real two-hook integration, all six exact component shapes.
        // Synthetic original implements ordered first-true rule selection.
        MULTI.store(1, Ordering::Release);
        FEATURE.store(129, Ordering::Release);
        for component in crate::schema::ALL {
            let spec = component.spec();
            unsafe {
                put(manager + 0x20 + spec.slot as usize * 8, node);
                put(node + 0xc, spec.slot);
                put(node + 0x18, spec.rules.len() as u16);
                for (i, wanted) in spec.rules.iter().enumerate() {
                    let entry = rule + i * 32;
                    let pred = predicate + i * 64;
                    let list = children + i * 512;
                    put(rules + i * 8, entry);
                    put(entry, wanted.target);
                    put(entry + 8, pred);
                    put(pred, image + wanted.vtable);
                    put(pred + 0x28, wanted.target);
                    if wanted.children == 0 {
                        put(pred + 8, wanted.direct_context);
                    } else {
                        put(pred + 8, list);
                        put(pred + 0x10, wanted.children);
                    }
                    if i == spec.show {
                        put(list + spec.contexts[0] * 8, conditions);
                        put(list + spec.contexts[1] * 8, conditions + 16);
                    }
                }
                if component == Component::StatusParent {
                    put(node + 0x20, node + 0x300);
                    put(node + 0x28, 4u16);
                    for (i, slot) in [62usize, 64, 63, 60].into_iter().enumerate() {
                        let child = node + 0x400 + i * 64;
                        put(node + 0x300 + i * 8, child);
                        put(child + 0xc, slot as u32);
                        put(manager + 0x20 + slot * 8, child);
                    }
                }
            }
            assert!(capture(&Process, image, node).is_ok(), "{component:?}");
            HARD_TARGET.store(0, Ordering::Release);
            let before = CALLS.load(Ordering::Relaxed);
            assert_eq!(invoke(node, 123), 4, "{component:?} receives Show wish");
            assert_eq!(CALLS.load(Ordering::Relaxed) - before, spec.rules.len());
            for (i, hard) in spec
                .rules
                .iter()
                .enumerate()
                .filter(|(_, r)| r.target & 0xa != 0)
            {
                HARD_TARGET.store(hard.target as usize, Ordering::Release);
                let before = CALLS.load(Ordering::Relaxed);
                assert_eq!(
                    invoke(node, 123),
                    hard.target as usize,
                    "{component:?} Hide priority"
                );
                assert_eq!(
                    CALLS.load(Ordering::Relaxed) - before,
                    i + 1,
                    "Show not evaluated"
                );
            }
            HARD_TARGET.store(0, Ordering::Release);
            FEATURE.store(192, Ordering::Release);
            assert_eq!(invoke(node, 123), 8, "{component:?} OFF original default");
            FEATURE.store(193, Ordering::Release);
            assert_eq!(invoke(node, 123), 4, "{component:?} ON again");
            // Every individual/mixed/all-off mask, using the real detours.
            for mask in 0u8..32 {
                crate::menu::publish(true, mask);
                let expected = if component.requested(FEATURE.load(Ordering::Acquire)) {
                    4
                } else {
                    8
                };
                assert_eq!(invoke(node, 123), expected, "{component:?} mask {mask:05b}");
                HARD_TARGET.store(4, Ordering::Release);
                assert_eq!(
                    invoke(node, 123),
                    4,
                    "disabled component still follows original Show"
                );
                HARD_TARGET.store(0, Ordering::Release);
            }
        }
        for slot in [64u32, 87] {
            unsafe {
                put(node + 0xc, slot);
            }
            assert_eq!(invoke(node, 123), 8, "sibling receives no wish");
        }
        unsafe {
            for target in targets {
                assert_eq!(crate::MH_DisableHook(target as _), 0);
                assert_eq!(crate::MH_RemoveHook(target as _), 0);
            }
            assert_ne!(VirtualFree(image as *mut _, 0, 0x8000), 0);
        }
        BASE.store(0, Ordering::Release);
        FEATURE.store(0, Ordering::Release);
        crate::runner::test_trampoline();
    }
}
