//! How the binary learns it was asked to stop: SIGINT (Ctrl-C), SIGTERM
//! (`systemctl --user stop`, plain `kill`) **or** SIGHUP (`tmux kill-session`
//! sends it to the pane's process group; a closed terminal, a dropped ssh).
//! One primitive so every run path — TUI console, headless, web — tears down
//! the SAME way.
//!
//! The wave-656 hole this closes: only Ctrl-C was caught, so a SIGTERM
//! killed drover without running its teardown — the local companion
//! (own process group, guarded by [`crate::localagent::LocalAgent`]'s
//! Drop) was never dropped and survived as an orphan, rejoining rooms
//! with nobody owning it. A stopped drover must stop its herd.
//!
//! The wave-827 hole, same class: SIGHUP was still on the DEFAULT killer —
//! `tmux kill-session` murdered the console mid-flight and the (respawned)
//! companion survived as an orphan with a subreaper parent (BACKLOG #35).
//! Reproduced live: kill -HUP to the console pid → console gone, companion
//! reparented, zero teardown words in the log.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

/// The installed stop flag lives here (not inside the init fn) so the
/// watchdog can raise it programmatically.
static FLAG: OnceLock<StopFlag> = OnceLock::new();

/// Raise the installed stop flag programmatically — the graceful half of
/// the watchdog's terminal-death path (the loop checks the flag every
/// tick, when it can reach its check at all).
pub fn request_stop() {
    if let Some(flag) = FLAG.get() {
        flag.0.store(true, Ordering::SeqCst);
    }
}

/// The installed stop flag. Poll it (the TUI's 250 ms loop) or await
/// [`wait`]; SIGINT, SIGTERM and SIGHUP all flip it, whichever lands first.
#[derive(Clone)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    #[must_use]
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Install the SIGINT/SIGTERM/SIGHUP listeners that flip the shared flag.
/// Idempotent: one listener set per process, whoever calls first wins.
/// Installing REPLACES the signals' default (terminate) for the rest of
/// the process — the only exit from then on is the caller's teardown,
/// which is exactly the point.
pub fn install_stop_flag() -> StopFlag {
    FLAG.get_or_init(|| {
        let flag = StopFlag(Arc::new(AtomicBool::new(false)));
        // POSIX: the registrations ARE the handler install and happen
        // HERE, synchronously: from this line on, a SIGTERM/SIGINT cannot
        // murder the process — the signal driver buffers the delivery
        // even before the receiver task first polls. Registering inside
        // the spawned task raced the very signal this exists to catch
        // (the test caught it dying). SIGHUP rides the same flag (827):
        // tmux kill-session, a closed terminal or a dropped ssh deliver
        // it to the console — the old default (terminate) skipped the
        // teardown and orphaned the companion.
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
            let mut int = signal(SignalKind::interrupt()).expect("install SIGINT handler");
            let mut hup = signal(SignalKind::hangup()).expect("install SIGHUP handler");
            let setter = Arc::clone(&flag.0);
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = term.recv() => {}
                        _ = int.recv() => {}
                        _ = hup.recv() => {}
                    }
                    setter.store(true, Ordering::SeqCst);
                }
            });
        }
        // Windows has no POSIX signals: a console process hears Ctrl-C,
        // the console's Close button and a system shutdown. Each listener
        // that the console refuses is skipped, not fatal. (The release
        // find of 2026-12-31: the unix module was compiled
        // unconditionally and the Windows build of the console — a
        // Release-only job, no CI builds it — died on tokio::signal::unix.)
        #[cfg(windows)]
        {
            let mut int = tokio::signal::windows::ctrl_c().expect("install Ctrl-C handler");
            let a = Arc::clone(&flag.0);
            tokio::spawn(async move {
                while int.recv().await.is_some() {
                    a.store(true, Ordering::SeqCst);
                }
            });
            if let Ok(mut close) = tokio::signal::windows::ctrl_close() {
                let b = Arc::clone(&flag.0);
                tokio::spawn(async move {
                    while close.recv().await.is_some() {
                        b.store(true, Ordering::SeqCst);
                    }
                });
            }
            if let Ok(mut shut) = tokio::signal::windows::ctrl_shutdown() {
                let c = Arc::clone(&flag.0);
                tokio::spawn(async move {
                    while shut.recv().await.is_some() {
                        c.store(true, Ordering::SeqCst);
                    }
                });
            }
        }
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

    /// The watchdog's graceful half (828): raising the stop programmatically
    /// must flip the SAME process-wide flag the loop polls. No pre-assert:
    /// sibling signal tests share this one flag (parallel test threads).
    /// A tokio test: install_stop_flag spawns the listener task on the
    /// runtime (like its siblings).
    #[tokio::test]
    async fn request_stop_flips_the_installed_flag() {
        let flag = install_stop_flag();
        request_stop();
        assert!(flag.requested(), "request_stop flips the shared flag");
    }

    /// The contract, for real: after the listeners are installed a SIGTERM
    /// to OUR OWN pid must flip the flag instead of killing the process
    /// (the wave-656 hole was exactly that a SIGTERM murdered drover
    /// mid-flight, orphaning its companion). No pre-assert on the flag:
    /// it is ONE process-wide instance and the sibling signal test below
    /// may have flipped it already (parallel test threads).
    #[cfg(unix)]
    #[tokio::test]
    async fn sigterm_flips_the_stop_flag_instead_of_killing_us() {
        let flag = install_stop_flag();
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

    /// SIGHUP rides the same contract (wave 827, BACKLOG #35): tmux
    /// kill-session / terminal close / dropped ssh used to hit the DEFAULT
    /// killer — the process died mid-flight with no teardown and the
    /// companion survived as an orphan (reproduced live: kill -HUP to the
    /// console pid → companion reparented to the user subreaper, zero
    /// teardown words in the log). The discriminant is ALREADY reaching
    /// this poll loop: without the registration the kill above murders
    /// the whole test binary.
    #[cfg(unix)]
    #[tokio::test]
    async fn sighup_flips_the_stop_flag_instead_of_killing_us() {
        let flag = install_stop_flag();
        std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -HUP {}", std::process::id()))
            .output()
            .expect("deliver SIGHUP to ourselves");
        for _ in 0..50 {
            if flag.requested() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        panic!("SIGHUP never flipped the stop flag — the default killer survived");
    }

    /// SIGINT (Ctrl-C) is the THIRD arm of the same select — and the
    /// original 656 hole was exactly a signal murdering drover mid-flight
    /// (no teardown, orphaned companion). A refactor that dropped the INT
    /// arm would reintroduce that class silently: TERM/HUP stay green
    /// while Ctrl-C kills the console. Same contract, for real: kill -INT
    /// to OUR OWN pid must flip the flag instead of killing us. No
    /// pre-assert: sibling signal tests share this one process-wide flag
    /// (parallel test threads).
    #[tokio::test]
    async fn sigint_flips_the_stop_flag_instead_of_killing_us() {
        let flag = install_stop_flag();
        std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("kill -INT {}", std::process::id()))
            .output()
            .expect("deliver SIGINT to ourselves");
        // The handler flips the flag within the poll cadence; a hang means
        // the signal was NOT caught (the old default would have killed us).
        for _ in 0..50 {
            if flag.requested() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        panic!("SIGINT never flipped the stop flag — the default killer survived");
    }
}
