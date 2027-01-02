//! Real-time priority for the thread that feeds the speaker, on Linux.
//!
//! It has about 10 ms to do very little work, and a gap is heard when it is late. At ordinary
//! priority it takes turns with whatever else keeps the processor busy, such as a compiler.
//! `cpal` only asks for real-time priority when it plays straight to a sound card, which it
//! does not do under `PipeWire`.

/// Makes the thread that calls it real-time, the first time it is called.
///
/// Keep one in the stream's callback: `cpal` starts the thread itself and hands it to
/// nobody, so the callback is the only code of ours that runs on it.
#[derive(Debug, Default)]
pub struct RealTimeOnce {
    asked: bool,
}

impl RealTimeOnce {
    /// Ask for real-time priority unless that was done before. Refusal is logged, and the
    /// thread goes on as it was.
    pub fn ask(&mut self, stream: &'static str) {
        if std::mem::replace(&mut self.asked, true) {
            return;
        }
        match make_real_time() {
            Ok(()) => tracing::info!(stream, "the audio thread is real-time"),
            Err(error) => tracing::warn!(
                stream,
                %error,
                "the audio thread is not real-time; sound may break up while the computer is busy"
            ),
        }
    }
}

/// Above every ordinary thread, and below `PipeWire`'s own threads (83 to 88), which must run
/// for this one to have anything to do.
const PRIORITY: libc::c_int = 20;

/// Make the calling thread real-time. Threads it starts are ordinary ones.
#[allow(
    unsafe_code,
    reason = "no safe wrapper sets the scheduling policy of a thread"
)]
fn make_real_time() -> std::io::Result<()> {
    let param = libc::sched_param {
        sched_priority: PRIORITY,
    };
    let policy = libc::SCHED_RR | libc::SCHED_RESET_ON_FORK;
    // SAFETY: 0 names the calling thread, and `param` outlives the call, which only reads it.
    let set = unsafe { libc::sched_setscheduler(0, policy, std::ptr::from_ref(&param)) };
    if set == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// The scheduling policy of the calling thread, without the flag that resets it.
    #[allow(
        unsafe_code,
        reason = "no safe wrapper reads the scheduling policy of a thread"
    )]
    fn policy() -> libc::c_int {
        // SAFETY: takes no pointers; 0 names the calling thread.
        unsafe { libc::sched_getscheduler(0) & !libc::SCHED_RESET_ON_FORK }
    }

    /// Whether this user may have real-time threads differs between computers, so both
    /// answers are checked against what the thread really became.
    #[test]
    fn the_thread_is_real_time_when_that_is_allowed_and_its_children_are_not() {
        let (before, asked, after, child) = std::thread::spawn(|| {
            let before = policy();
            let asked = make_real_time();
            let child = std::thread::spawn(policy).join().unwrap();
            (before, asked, policy(), child)
        })
        .join()
        .unwrap();
        match asked {
            Ok(()) => assert_eq!(after, libc::SCHED_RR),
            Err(error) => {
                assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
                assert_eq!(after, before);
            }
        }
        assert_ne!(child, libc::SCHED_RR);
    }

    #[test]
    fn it_is_asked_for_once() {
        let capture = photon_observability_test::LogCapture::new();
        let asked_again = std::thread::spawn(move || {
            capture.run(|| {
                let mut real_time = RealTimeOnce::default();
                real_time.ask("first");
                real_time.ask("second");
            });
            let named = |stream| {
                let events = capture.events();
                events.iter().any(|e| e.field("stream") == Some(stream))
            };
            (named("first"), named("second"))
        })
        .join()
        .unwrap();
        assert_eq!(asked_again, (true, false));
    }
}
