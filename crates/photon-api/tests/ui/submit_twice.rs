// A gate token is spent by the step that takes it: submitting twice with one `Vault<Asking>`
// does not compile, and neither does restoring from a gate that is not open.
use photon_api::session::{Password, Session, SignedOut};
use photon_api::vault::{Asking, Vault, VaultApi};

fn submit_twice<V: VaultApi>(vault: &V, gate: Vault<Asking>) {
    drop(vault.submit(
        gate,
        Password::new(String::new()),
        Password::new(String::new()),
    ));
    drop(vault.submit(
        gate,
        Password::new(String::new()),
        Password::new(String::new()),
    ));
}

fn restore_asking<V: VaultApi>(vault: &V, gate: Vault<Asking>, session: Session<SignedOut>) {
    drop(vault.opened(gate, session));
}

fn main() {}
