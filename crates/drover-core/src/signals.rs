//! How the binary learns it was asked to stop: SIGINT (Ctrl-C) **or**
//! SIGTERM (`systemctl --user stop`, plain `kill`). One primitive so every
//! run path — TUI console, headless, web — tears down the SAME way.
//!
//! The wave-656 hole this closes: only Ctrl-C was caught, so a SIGTERM
//! killed drover without running its teardown — the local companion
//! (own process group, guarded by [`crate::localagent::LocalAgent`]'s
//! Drop) was never dropped and survived as an orphan, rejoining rooms
//! with nobody owning it. A stopped drover must stop its herd.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// The installed stop flag. Poll it (the TUI's 250 ms loop) or await
/// [`wait`]; SIGINT and SIGTERM both flip it, whichever lands first.
#[derive(Clone)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    #[must_use]
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Install the SIGINT/SIGTERM listeners that flip the shared flag.
/// Idempotent: one listener set per process, whoever calls first wins.
/// Installing REPLACES the signals' default (terminate) for the rest of
/// the process — the only exit from then on is the caller's teardown,
/// which is exactly the point.
pub fn install_stop_flag() -> StopFlag {
    static FLAG: OnceLock<StopFlag> = OnceLock::new();
    FLAG.get_or_init(|| {
        use tokio::signal::unix::{signal, SignalKind};
        // The registrations ARE the handler install and happen HERE,
        // synchronously: from this line on, a SIGTERM/SIGINT cannot
        // murder the process — the signal driver buffers the delivery
        // even before the receiver task first polls. Registering inside
        // the spawned task raced the very signal this exists to catch
        // (the test caught it dying).
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        let mut int = signal(SignalKind::interrupt()).expect("install SIGINT handler");
        let flag = StopFlag(Arc::new(AtomicBool::new(false)));
        let setter = flag.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = int.recv() => {}
                }
                setter.0.store(true, Ordering::SeqCst);
            }
        });
        flag
    })
    .clone()
}

/// Await the stop request (the await-based paths: headless, web front).
/// Installs the listeners if not yet installed.
pub async fn wait() {
    let flag = install_stop_flag();
    while !flag.requested() {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract, for real: after the listeners are installed a SIGTERM
    /// to OUR OWN pid must flip the flag instead of killing the process
    /// (the wave-656 hole was exactly that a SIGTERM murdered drover
    /// mid-flight, orphaning its companion).
    #[tokio::test]
    async fn sigterm_flips_the_stop_flag_instead_of_killing_us() {
        let flag = install_stop_flag();
        assert!(!flag.requested(), "nobody asked to stop yet");
        std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -TERM {}", std::process::id()))
            .output()
            .expect("deliver SIGTERM to ourselves");
        // The handler flips the flag within the poll cadence; a hang means
        // the signal was NOT caught (the old default would have killed us).
        for _ in 0..50 {
            if flag.requested() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        panic!("SIGTERM never flipped the stop flag — the default killer survived");
    }
}
