//! The harness for generic contract suites (feature `contract-tests`).
//!
//! A suite is one function per area, `fn <area>_contract<C: AreaApi>(make: impl Fn() -> C)`,
//! that builds a [`Contract`] of named checks and runs it. Every check gets a fresh `C`, so
//! checks cannot depend on each other, and a failing run names the area, the check and the
//! reason. `photon-core` runs each suite against `FakeCore`; the lanes add the suites.

pub mod actions;
pub mod calls;
pub mod camera_effects;
pub mod drafts;
pub mod encryption;
pub mod events;
pub mod leave;
pub mod media;
pub mod mentions;
pub mod navigation;
pub mod rooms;
pub mod session;
pub mod share;
pub mod timeline;
pub mod voice;

use std::fmt;

/// One named check over a fresh `C`. It returns the reason it failed.
pub struct Check<C> {
    pub name: &'static str,
    pub run: fn(&C) -> Result<(), String>,
}

/// A check that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub area: &'static str,
    pub check: &'static str,
    pub reason: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} contract: check `{}` failed: {}",
            self.area, self.check, self.reason
        )
    }
}

/// Every check of one run that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failures(pub Vec<Failure>);

impl fmt::Display for Failures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, failure) in self.0.iter().enumerate() {
            if n > 0 {
                writeln!(f)?;
            }
            write!(f, "{failure}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Failures {}

/// The checks of one area.
pub struct Contract<C> {
    area: &'static str,
    checks: Vec<Check<C>>,
}

impl<C> Contract<C> {
    #[must_use]
    pub const fn new(area: &'static str) -> Self {
        Self {
            area,
            checks: Vec::new(),
        }
    }

    #[must_use]
    pub fn check(mut self, name: &'static str, run: fn(&C) -> Result<(), String>) -> Self {
        self.checks.push(Check { name, run });
        self
    }

    /// How many checks the suite has.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.checks.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.checks.is_empty()
    }

    /// Run every check on its own `make()`, and collect every failure rather than stopping
    /// at the first.
    ///
    /// # Errors
    ///
    /// [`Failures`] listing each check that failed, or that was run on an empty suite.
    pub fn run(&self, make: impl Fn() -> C) -> Result<(), Failures> {
        if self.checks.is_empty() {
            return Err(Failures(vec![Failure {
                area: self.area,
                check: "(none)",
                reason: "the suite has no checks, so it proves nothing".to_owned(),
            }]));
        }
        let failures: Vec<Failure> = self
            .checks
            .iter()
            .filter_map(|check| {
                (check.run)(&make()).err().map(|reason| Failure {
                    area: self.area,
                    check: check.name,
                    reason,
                })
            })
            .collect();
        if failures.is_empty() {
            Ok(())
        } else {
            Err(Failures(failures))
        }
    }
}

/// `Ok` when `actual == expected`, else a reason that shows both.
///
/// # Errors
///
/// The reason, when they differ.
pub fn expect_eq<T: PartialEq + fmt::Debug>(
    what: &str,
    actual: &T,
    expected: &T,
) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{what}: expected {expected:?}, got {actual:?}"))
    }
}

#[cfg(test)]
mod tests {
    // A test that must fail loudly may panic; the check fns return Result by contract.
    #![allow(clippy::panic, clippy::unnecessary_wraps)]

    use std::cell::Cell;

    use super::*;

    fn passes(_: &Cell<u8>) -> Result<(), String> {
        Ok(())
    }

    fn fails(_: &Cell<u8>) -> Result<(), String> {
        Err("it broke".to_owned())
    }

    fn bumps_then_expects_one(counter: &Cell<u8>) -> Result<(), String> {
        counter.set(counter.get().saturating_add(1));
        expect_eq("counter", &counter.get(), &1)
    }

    #[test]
    fn a_passing_suite_is_ok() {
        let suite = Contract::new("demo").check("a", passes).check("b", passes);
        assert_eq!(suite.len(), 2);
        assert_eq!(suite.run(|| Cell::new(0)), Ok(()));
    }

    #[test]
    fn every_failure_is_collected_and_named() {
        let suite = Contract::new("demo")
            .check("ok", passes)
            .check("bad", fails)
            .check("worse", fails);
        let Err(failures) = suite.run(|| Cell::new(0)) else {
            panic!("a suite with failing checks must fail");
        };
        assert_eq!(failures.0.len(), 2);
        assert_eq!(
            failures.to_string(),
            "demo contract: check `bad` failed: it broke\ndemo contract: check `worse` failed: it broke"
        );
    }

    #[test]
    fn each_check_gets_a_fresh_subject() {
        let suite = Contract::new("demo")
            .check("first", bumps_then_expects_one)
            .check("second", bumps_then_expects_one);
        assert_eq!(suite.run(|| Cell::new(0)), Ok(()));
    }

    #[test]
    fn an_empty_suite_fails_instead_of_proving_nothing() {
        let suite: Contract<Cell<u8>> = Contract::new("demo");
        assert!(suite.is_empty());
        let Err(failures) = suite.run(|| Cell::new(0)) else {
            panic!("an empty suite must not pass");
        };
        assert!(failures.to_string().contains("no checks"), "{failures}");
    }

    #[test]
    fn expect_eq_shows_both_sides() {
        assert_eq!(expect_eq("n", &1, &1), Ok(()));
        assert_eq!(
            expect_eq("n", &1, &2),
            Err("n: expected 2, got 1".to_owned())
        );
    }
}
