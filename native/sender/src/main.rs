//! The executable a hook runs. Always ends with status 0 and writes nothing.

#![deny(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use agent_watch_sender::machine::System;
use agent_watch_sender::{default_endpoint, run};

fn main() {
    // A panic prints a message and ends the process with a failure — an error in the agent's
    // terminal, from a program whose one promise is to stay out of the way. Whatever broke,
    // the hook is over and the agent goes on.
    std::panic::set_hook(Box::new(|_| std::process::exit(0)));

    // Not `args()`: that one panics on an argument that is not Unicode.
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    // Not `var`: a variable that is not Unicode is one this hook does not use.
    let fallback = default_endpoint(|name| std::env::var_os(name)?.into_string().ok());
    let _ = run(
        &arguments,
        std::io::stdin(),
        &System::current(),
        fallback.as_deref(),
    );
}
