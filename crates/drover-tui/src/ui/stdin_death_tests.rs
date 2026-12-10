
use super::stdin_dead;

/// HUP/ERR/NVAL are the kernel's "this fd is gone" words; POLLIN is
/// traffic (input waiting) and must NEVER read as death — a busy
/// terminal is the opposite of a dead one.
#[test]
fn hangup_words_are_death_and_input_is_not() {
    assert!(stdin_dead(libc::POLLHUP), "hangup is the death word");
    assert!(stdin_dead(libc::POLLERR), "error condition is death");
    assert!(stdin_dead(libc::POLLNVAL), "invalid fd is death");
    assert!(!stdin_dead(0), "silence is a healthy terminal");
    assert!(!stdin_dead(libc::POLLIN), "input pending is ALIVE");
    assert!(
        stdin_dead(libc::POLLIN | libc::POLLHUP),
        "readable AND hung up: death wins"
    );
}
