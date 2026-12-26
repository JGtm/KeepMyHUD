//! Original per-frame control requests, from the script fiber only.
use crate::Api;
pub const DISABLE: u64 = 0xf863094301664992;
pub const ACTIONS: [u32; 6] = [
    0x07ce1e61, // input_attack
    0xf84fa74f, // input_aim
    0xf4330038, // input_veh_attack
    0xd7cafcef, // input_veh_aim
    0x27ad4433, // input_veh_passenger_attack
    0xee2804d0, // input_veh_passenger_aim
];
pub fn controls_ready(api: &Api) -> bool {
    if unsafe { (api.native_exists)(DISABLE) } == 0 {
        crate::log(
            "Control safeguards unavailable: native missing; public SDK navigation remains available",
        );
        return false;
    }
    let mut code = [0u8; 83];
    let base = crate::BASE.load(std::sync::atomic::Ordering::Acquire);
    if crate::read_bytes(base + 0x4bc94f0, &mut code).is_none()
        || code.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        }) != 0xe263834aa7609aaa
    {
        crate::log(
            "Control safeguards unavailable: original control-native code mismatch/conflict",
        );
        return false;
    }
    true
}
pub fn suppress(api: &Api) {
    // Native p0=0, p1=action Hash, p2=true (three zero-extended VM cells).
    // Reissue only while open/closing drain. Never ENABLE: it could undo a
    // different script's suppression. Original requests expire with their frame.
    for action in &ACTIONS {
        unsafe {
            (api.native_init)(DISABLE);
            (api.native_push)(0);
            (api.native_push)(u64::from(*action));
            (api.native_push)(1);
            (api.native_call)();
        }
    }
}

// The SDK removes records by module at unload. Never call host code from
// DllMain. Only the menu state mutex protects this non-copyable token.
struct Stack {
    module: usize,
    push: unsafe extern "C" fn(crate::Handle, *const i8, u32) -> i32,
    pop: unsafe extern "C" fn(i32) -> i32,
    is_top: unsafe extern "C" fn(i32) -> i32,
}
#[derive(Default)]
pub struct Owner {
    top: Option<unsafe extern "C" fn(*mut i8, i32) -> i32>,
    stack: Option<Stack>,
    id: Option<i32>,
}
impl Owner {
    pub fn new(api: &Api) -> Self {
        let stack = match (
            api.owner_push,
            api.owner_pop,
            api.owner_is_top,
            api.owner_top,
        ) {
            (Some(push), Some(pop), Some(is_top), Some(_)) if api.module != 0 => Some(Stack {
                module: api.module,
                push,
                pop,
                is_top,
            }),
            _ => None,
        };
        Self {
            top: api.owner_top,
            stack,
            id: None,
        }
    }
    pub fn mode(&self) -> &'static str {
        if self.stack.is_some() {
            "managed"
        } else if self.top.is_some() {
            "observe only"
        } else {
            "legacy"
        }
    }
    pub fn allows(&self, open: bool) -> bool {
        let Some(top) = self.top else { return true };
        if open && let Some(stack) = &self.stack {
            return self.id.is_some_and(|id| unsafe { (stack.is_top)(id) != 0 });
        }
        // Both hosts allow a null buffer with capacity zero.
        unsafe { top(std::ptr::null_mut(), 0) == 0 }
    }
    pub fn acquire(&mut self) -> bool {
        if self.id.is_some() || !self.allows(false) {
            return false;
        }
        let Some(stack) = &self.stack else {
            return true;
        };
        // Priority only. Keep the existing per-frame keyboard/pad blocks
        // so an interrupted script cannot leave a permanent game input mask.
        let id = unsafe { (stack.push)(stack.module as crate::Handle, c"KeepMyHUD".as_ptr(), 0) };
        if id <= 0 {
            return false;
        }
        self.id = Some(id);
        if !self.allows(true) {
            self.release();
            return false;
        }
        true
    }
    pub fn release(&mut self) {
        if let (Some(stack), Some(id)) = (&self.stack, self.id.take())
            && unsafe { (stack.pop)(id) } == 0
        {
            crate::log("Input owner already absent on release");
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.release();
    }
}
