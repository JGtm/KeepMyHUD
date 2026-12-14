//! Independent initialized features, not a runner-version gate for the menu.
#[derive(Clone, Copy, Debug, Default)]
pub struct Capabilities {
    pub hud: bool,
    pub render: bool,
    pub keyboard: bool,
    pub controller: bool,
    pub mouse: bool,
    pub controls: bool,
}
impl Capabilities {
    pub fn menu(self) -> bool {
        self.hud && self.render && (self.keyboard || self.controller || self.mouse)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_is_independent_of_mouse_backend() {
        let c = Capabilities {
            hud: true,
            render: true,
            keyboard: true,
            ..Capabilities::default()
        };
        assert!(c.menu() && !c.mouse && !c.controller);
        assert!(
            Capabilities {
                keyboard: false,
                controller: true,
                ..c
            }
            .menu()
        );
        assert!(!Capabilities { render: false, ..c }.menu());
        assert!(!Capabilities { hud: false, ..c }.menu());
        assert!(
            !Capabilities {
                keyboard: false,
                ..c
            }
            .menu()
        );
    }
}
