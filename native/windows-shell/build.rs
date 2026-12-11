//! Compiles the windows in `ui/` with the Fluent style, the one Slint picks for Windows.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    if let Err(error) = slint_build::compile_with_config("ui/widget.slint", config) {
        panic!("ui/widget.slint: {error}");
    }
}
