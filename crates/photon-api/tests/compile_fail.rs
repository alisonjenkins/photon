//! Misuse that must not compile (spec 016 FR-019). One case per misuse in `tests/ui/`; the
//! expected compiler output sits next to each as `.stderr`.
//!
//! Regenerate the `.stderr` files after a compiler upgrade with `TRYBUILD=overwrite`.

#[test]
fn misuse_does_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}
