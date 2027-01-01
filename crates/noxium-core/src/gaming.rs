//! Conservative, reversible gaming-profile model. Platform adapters apply changes separately.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GamingProfile {
    pub name: String,
    pub pause_animations: bool,
    pub suppress_noxium_notifications: bool,
    pub suppress_os_notifications: bool,
    pub preferred_power_mode: PowerMode,
    pub restore_on_exit: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum PowerMode {
    Unchanged,
    Balanced,
    BestPerformance,
}

impl Default for GamingProfile {
    fn default() -> Self {
        Self {
            name: "Focus".into(),
            pause_animations: true,
            suppress_noxium_notifications: true,
            suppress_os_notifications: false,
            preferred_power_mode: PowerMode::Unchanged,
            restore_on_exit: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change<T> {
    pub previous: T,
    pub applied: T,
}

impl<T: PartialEq> Change<T> {
    /// A restore operation is safe only if the current value is still the one we applied.
    pub fn can_restore(&self, current: &T) -> bool {
        current == &self.applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_does_not_clobber_a_later_user_change() {
        let change = Change { previous: 1, applied: 2 };
        assert!(change.can_restore(&2));
        assert!(!change.can_restore(&3));
    }
}
