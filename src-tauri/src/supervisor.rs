//! Single-writer FDPI mode supervisor.
//!
//! All FDPI transitions acquire the same guard. This prevents the supervisor loop,
//! tray actions, auto-connect and UI commands from racing each other (two sidecars
//! or a proxy overwritten after quit).

use std::sync::{Mutex, MutexGuard, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetMode {
    Disconnected,
    DpiActive,
    Transitioning,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct ModeGuard<'a> {
    supervisor: &'a NetworkSupervisor,
    previous: NetMode,
    target: NetMode,
    committed: bool,
}

impl ModeGuard<'_> {
    pub fn commit(mut self) {
        *lock(&self.supervisor.mode) = self.target;
        self.committed = true;
    }
}

impl Drop for ModeGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            *lock(&self.supervisor.mode) = self.previous;
        }
    }
}

pub struct NetworkSupervisor {
    mode: Mutex<NetMode>,
}

static SUPERVISOR: OnceLock<NetworkSupervisor> = OnceLock::new();

pub fn init(initial: NetMode) -> &'static NetworkSupervisor {
    SUPERVISOR.get_or_init(|| NetworkSupervisor {
        mode: Mutex::new(initial),
    })
}

pub fn begin(target: NetMode, allow_same: bool) -> Result<ModeGuard<'static>, String> {
    let supervisor = init(NetMode::Disconnected);
    let mut mode = lock(&supervisor.mode);
    let previous = *mode;

    if previous == NetMode::Transitioning {
        return Err("Ağ geçişi sürüyor; lütfen bekleyin.".to_string());
    }
    if !allow_same && previous == target && target != NetMode::Disconnected {
        return Err("Seçilen ağ modu zaten aktif.".to_string());
    }

    *mode = NetMode::Transitioning;
    drop(mode);
    Ok(ModeGuard {
        supervisor,
        previous,
        target,
        committed: false,
    })
}

pub fn current() -> NetMode {
    *lock(&init(NetMode::Disconnected).mode)
}

/// Used only on shutdown: wake a stuck transition without waiting for its guard.
pub fn force_disconnected() {
    *lock(&init(NetMode::Disconnected).mode) = NetMode::Disconnected;
}
