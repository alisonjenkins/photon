// A GUI crate must not be able to implement the core. `PhotonCore` is sealed, and the seal is
// only nameable with feature `implementor`, which only photon-core turns on.
//
// This case names the seal and nothing else, so adding a method or a feature trait to the
// contract never changes its expected output. It used to implement every feature trait,
// which made every contract PR edit this file and its `.stderr`, and two PRs that each
// re-blessed it turned main red once both landed.
use photon_api::sealed::Sealed;

struct Gui;

impl Sealed for Gui {}

fn main() {}
