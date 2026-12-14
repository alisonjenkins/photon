//! Misuse that must not compile (spec 016 FR-019). One case per misuse in `tests/ui/`; the
//! expected compiler output sits next to each as `.stderr`.
//!
//! Regenerate the `.stderr` files after a compiler upgrade with `TRYBUILD=overwrite`.

// Another crate in the same build (photon-core) enables `implementor`, which is exactly what
// these cases prove a GUI cannot do; run this test with `cargo test -p photon-api`.
#[test]
#[cfg_attr(
    feature = "implementor",
    ignore = "`implementor` is on in this build; run `cargo test -p photon-api --test compile_fail`"
)]
fn misuse_does_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}
