//! The desktop binary's door (0.7 slice 1): a shim over the library.
//! Android's gradle builds the SAME package as a `lib` (staticlib +
//! cdylib for the NDK, rlib for the tests) and enters through the
//! mobile entry point in lib.rs; the bin stays the desktop's — one
//! function, nothing here to drift between the platforms.

fn main() {
    drover_app_lib::run()
}
