//! The passphrase gate in front of session restore, served through `VaultApi`.
//!
//! The [`Gate`] state machine and the [`VaultPort`] behind it are the ones the Bevy prompt
//! uses; this module holds them for a GUI that only has `photon-api`. With no port the core
//! has no gate: the store counts as open.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::session::{BoxFuture, Password};
use photon_api::vault::{Mode, Stage, Vault, VaultApi, VaultSlot, VaultVm};
use tracing::Instrument;

use crate::client_port::SessionPort;
use crate::passphrase::{Gate, VaultPort, view_model};
use crate::{Core, request_ui_wake};

/// What the vault service shares with the futures it hands out.
pub struct VaultShared {
    vm: Observable<VaultVm>,
    gate: Mutex<Gate>,
    port: Mutex<Option<Arc<dyn VaultPort>>>,
}

impl std::fmt::Debug for VaultShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultShared")
            .field("gate", &self.gate)
            .finish_non_exhaustive()
    }
}

fn vm_of(gate: Gate) -> VaultVm {
    VaultVm {
        stage: gate.stage(),
        prompt: view_model(&gate),
    }
}

/// The token for where the gate stands. A stage with no question open, such as one reached
/// by a token that was spent twice, shows as unavailable.
const fn slot_of(stage: Stage) -> VaultSlot {
    match stage {
        Stage::Open => VaultSlot::Open(Vault::open()),
        Stage::Ask(mode) => VaultSlot::Asking(Vault::asking(mode)),
        Stage::Checking | Stage::Unavailable | Stage::Working(_) => {
            VaultSlot::Unavailable(Vault::unavailable())
        }
    }
}

impl Default for VaultShared {
    fn default() -> Self {
        Self::new()
    }
}

impl VaultShared {
    #[must_use]
    pub fn new() -> Self {
        let gate = Gate::new();
        Self {
            vm: Observable::new(vm_of(gate), request_ui_wake),
            gate: Mutex::new(gate),
            port: Mutex::new(None),
        }
    }

    pub const fn vm(&self) -> &Observable<VaultVm> {
        &self.vm
    }

    /// Put the gate in front of the saved session, behind `port`.
    pub fn use_port(&self, port: Arc<dyn VaultPort>) {
        *self.port.lock().unwrap_or_else(PoisonError::into_inner) = Some(port);
    }

    fn port(&self) -> Option<Arc<dyn VaultPort>> {
        self.port
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Change the gate under one lock and publish what it shows; `change` returns what the
    /// caller needs from the same step.
    fn step<R>(&self, change: impl FnOnce(&mut Gate) -> R) -> R {
        let mut gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
        let result = change(&mut gate);
        self.vm.publish(vm_of(*gate));
        drop(gate);
        result
    }

    fn slot(&self) -> VaultSlot {
        slot_of(self.step(|gate| gate.stage()))
    }
}

impl<P: SessionPort> VaultApi for Core<P> {
    fn vault(&self) -> &Observable<VaultVm> {
        self.vault.vm()
    }

    fn gate(&self) -> Vault<photon_api::vault::Checking> {
        self.vault.step(|gate| {
            *gate = if self.vault.port().is_some() {
                Gate::new()
            } else {
                Gate::passed()
            }
        });
        Vault::checking()
    }

    fn probe(&self, _: Vault<photon_api::vault::Checking>) -> BoxFuture<VaultSlot> {
        let shared = Arc::clone(&self.vault);
        let Some(port) = shared.port() else {
            return Box::pin(async move { shared.slot() });
        };
        let exists = port.exists();
        Box::pin(
            async move {
                let answer = exists.await;
                shared.step(|gate| gate.probed(answer));
                shared.slot()
            }
            .instrument(tracing::info_span!("vault.probe")),
        )
    }

    fn retry(
        &self,
        gate: Vault<photon_api::vault::Unavailable>,
    ) -> Vault<photon_api::vault::Checking> {
        self.vault.step(|state| {
            state.retry();
        });
        gate.retrying()
    }

    fn submit(
        &self,
        _: Vault<photon_api::vault::Asking>,
        passphrase: Password,
        confirm: Password,
    ) -> BoxFuture<VaultSlot> {
        let shared = Arc::clone(&self.vault);
        let attempt = shared.step(|gate| gate.submit_secret(passphrase, &confirm));
        let (Some(attempt), Some(port)) = (attempt, shared.port()) else {
            return Box::pin(async move { shared.slot() });
        };
        let run = attempt.run(port.as_ref());
        Box::pin(
            async move {
                let result = run.await;
                shared.step(|gate| gate.opened(result));
                shared.slot()
            }
            .instrument(tracing::info_span!("vault.submit")),
        )
    }

    fn forget_saved(&self, gate: Vault<photon_api::vault::Asking>) -> BoxFuture<VaultSlot> {
        let shared = Arc::clone(&self.vault);
        let due = gate.mode() == Mode::Unlock && shared.step(Gate::forget);
        let Some(port) = shared.port().filter(|_| due) else {
            return Box::pin(async move { shared.slot() });
        };
        let forgetting = port.forget();
        Box::pin(
            async move {
                let result = forgetting.await;
                shared.step(|gate| gate.forgot(result));
                shared.slot()
            }
            .instrument(tracing::info_span!("vault.forget")),
        )
    }
}
