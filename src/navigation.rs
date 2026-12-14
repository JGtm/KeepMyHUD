//! SDK navigation events, bounded until the script fiber consumes them.
use std::collections::VecDeque;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}
pub const ITEMS: [usize; 11] = [1, 2, 4, 5, 6, 7, 8, 10, 11, 12, 13];
pub const KEYS: [u32; 6] = [0x26, 0x28, 0x25, 0x27, 0x0d, 0x1b];
pub const fn keyboard(vk: u32) -> Option<Action> {
    match vk {
        0x26 => Some(Action::Up),
        0x28 => Some(Action::Down),
        0x25 => Some(Action::Left),
        0x27 => Some(Action::Right),
        0x0d => Some(Action::Confirm),
        0x1b => Some(Action::Back),
        _ => None,
    }
}
pub const fn pad(vk: u32) -> Option<Action> {
    match vk {
        0xcb => Some(Action::Up),
        0xcc => Some(Action::Down),
        0xcd => Some(Action::Left),
        0xce => Some(Action::Right),
        0xc3 => Some(Action::Confirm),
        0xc4 => Some(Action::Back),
        _ => None,
    }
}
pub struct Navigation {
    pub selected: usize,
    pub pointer: bool,
    pending: VecDeque<Action>,
    keys: u8,
    pads: u32,
}
impl Default for Navigation {
    fn default() -> Self {
        Self {
            selected: 1,
            pointer: false,
            pending: VecDeque::new(),
            keys: 0,
            pads: 0,
        }
    }
}
impl Navigation {
    pub fn begin(&mut self) {
        self.clear();
        self.selected = 1;
        self.pointer = false;
    }
    pub fn clear_actions(&mut self) {
        self.pending.clear();
    }
    pub fn clear(&mut self) {
        self.clear_actions();
        self.keys = 0;
        self.pads = 0;
    }
    pub fn key_state(&mut self, vk: u32, up: bool, open: bool) {
        if let Some(i) = KEYS.iter().position(|k| *k == vk) {
            if up {
                self.keys &= !(1 << i);
            } else if open {
                self.keys |= 1 << i;
            }
        }
    }
    pub fn pad_edge(&mut self, vk: u32, repeat: bool, up: bool, open: bool) -> bool {
        let Some(index) = vk.checked_sub(0xc3).filter(|i| *i < 24) else {
            return false;
        };
        let bit = 1u32 << index;
        let was = self.pads & bit != 0;
        if up {
            self.pads &= !bit;
        } else if open {
            self.pads |= bit;
        }
        open && !up && !repeat && !was
    }
    pub fn held_keys(&self) -> impl Iterator<Item = u32> + '_ {
        KEYS.into_iter()
            .enumerate()
            .filter(|(i, _)| self.keys & (1 << i) != 0)
            .map(|(_, k)| k)
    }
    pub fn pad_held(&self) -> bool {
        [0xc3u32, 0xc4, 0xcb, 0xcc, 0xcd, 0xce]
            .into_iter()
            .any(|k| self.pads & (1 << (k - 0xc3)) != 0)
    }
    pub fn held(&self) -> bool {
        self.keys != 0 || self.pad_held()
    }
    pub fn push(&mut self, action: Action) {
        self.pointer = false;
        if self.pending.len() < 32 {
            self.pending.push_back(action);
        }
    }
    pub fn pop(&mut self) -> Option<Action> {
        self.pending.pop_front()
    }
    pub fn move_selection(&mut self, down: bool) {
        let i = ITEMS.iter().position(|i| *i == self.selected).unwrap_or(0);
        self.selected = ITEMS[(i + if down { 1 } else { ITEMS.len() - 1 }) % ITEMS.len()];
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_item_reachable_and_queue_bounded() {
        let mut n = Navigation::default();
        for item in ITEMS {
            assert_eq!(n.selected, item);
            n.move_selection(true);
        }
        assert_eq!(n.selected, 1);
        n.move_selection(false);
        assert_eq!(n.selected, 13);
        for _ in 0..100 {
            n.push(Action::Confirm);
        }
        assert_eq!(std::iter::from_fn(|| n.pop()).count(), 32);
    }
    #[test]
    fn held_edges_survive_close_but_not_focus_loss() {
        let mut n = Navigation::default();
        assert!(n.pad_edge(0xc3, false, false, true));
        assert!(!n.pad_edge(0xc3, false, false, true));
        n.key_state(0x0d, false, true);
        n.push(Action::Confirm);
        n.clear_actions();
        assert!(n.held() && n.pop().is_none());
        n.pad_edge(0xc3, false, true, false);
        n.key_state(0x0d, true, false);
        assert!(!n.held());
        n.key_state(0x26, false, false);
        assert!(!n.held());
        n.key_state(0x26, false, true);
        n.clear();
        assert!(!n.held());
    }
}
