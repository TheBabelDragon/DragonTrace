//! Application phase state machine. Fail-closed on any failed transition.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPhase {
    Boot,
    IdentityReady,
    BleActive,
    /// Gateway only: ready to accept inbound sync.
    SyncListener,
    Running,
    Fault,
}

impl AppPhase {
    pub fn transition(self, ok: bool) -> AppPhase {
        if !ok {
            return AppPhase::Fault;
        }
        match self {
            AppPhase::Boot => AppPhase::IdentityReady,
            AppPhase::IdentityReady => AppPhase::BleActive,
            AppPhase::BleActive => AppPhase::SyncListener,
            AppPhase::SyncListener => AppPhase::Running,
            AppPhase::Running => AppPhase::Running,
            AppPhase::Fault => AppPhase::Fault,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_on_failure() {
        assert_eq!(AppPhase::Boot.transition(false), AppPhase::Fault);
        assert_eq!(AppPhase::Running.transition(false), AppPhase::Fault);
    }

    #[test]
    fn happy_path() {
        let mut p = AppPhase::Boot;
        p = p.transition(true);
        assert_eq!(p, AppPhase::IdentityReady);
        p = p.transition(true);
        assert_eq!(p, AppPhase::BleActive);
        p = p.transition(true);
        assert_eq!(p, AppPhase::SyncListener);
        p = p.transition(true);
        assert_eq!(p, AppPhase::Running);
    }
}
