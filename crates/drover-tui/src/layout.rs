//! Non-Latin ctrl-chords resolve to their PHYSICAL key (herdr #1079/#4961).
//!
//! On a Russian ЙЦУКЕН layout the key that prints `с` IS the Latin C key:
//! the operator pressing ctrl+с means ctrl+c, and every chord the console
//! owns must answer there. Without the rewrite the chord is a dead key —
//! crossterm delivers `Char('с') + CONTROL`, no routing arm matches it, and
//! in direct mode `keys::translate` finds no byte to send (a bare-CONTROL
//! Cyrillic char has no ASCII control byte — it fell through to `Nothing`).
//!
//! The rewrite follows herdr's gate exactly: ONLY the bare CONTROL modifier
//! (Shift chords keep the layout character — a terminal that reports them
//! delivers them as text; ctrl+alt may be AltGr typing it; super/meta die
//! downstream in the exotic-chord gate), and only keys WITH a control byte —
//! the 26 QWERTY letter keys. `ё` (the backtick key), `ж`/`э`/`б`/`ю`
//! (punctuation keys) have no control byte and stay untouched.
//!
//! Plain typing is NEVER touched: без ctrl кириллица остаётся кириллицей —
//! the compose line, the palette filter and every editor keep typing Russian.
//!
//! The table is the physical-key correspondence of the standard ЙЦУКЕН
//! layout, not transliteration: ctrl+к is ctrl+R (к sits on the R key), not
//! ctrl+k. Ukrainian `і` occupies the same layout's S key, so it rides too.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The Latin letter printed on the same physical key as `ch` in the
/// standard ЙЦУКЕН layout. `None` for every key without a control byte.
fn physical_key(ch: char) -> Option<char> {
    let base = match ch.to_lowercase().next()? {
        'й' => 'q',
        'ц' => 'w',
        'у' => 'e',
        'к' => 'r',
        'е' => 't',
        'н' => 'y',
        'г' => 'u',
        'ш' => 'i',
        'щ' => 'o',
        'з' => 'p',
        'ф' => 'a',
        'ы' | 'і' => 's',
        'в' => 'd',
        'а' => 'f',
        'п' => 'g',
        'р' => 'h',
        'о' => 'j',
        'л' => 'k',
        'д' => 'l',
        'я' => 'z',
        'ч' => 'x',
        'с' => 'c',
        'м' => 'v',
        'и' => 'b',
        'т' => 'n',
        'ь' => 'm',
        _ => return None,
    };
    Some(base)
}

/// Rewrite a bare-CONTROL Cyrillic chord to its physical Latin key.
/// Everything else passes through byte-identical.
pub(crate) fn latinize_ctrl(mut key: KeyEvent) -> KeyEvent {
    if key.modifiers != KeyModifiers::CONTROL {
        return key;
    }
    if let KeyCode::Char(c) = key.code {
        if let Some(base) = physical_key(c) {
            key.code = KeyCode::Char(base);
        }
    }
    key
}
