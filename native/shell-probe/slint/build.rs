//! Compiles `ui/probe.slint` with the Fluent style, the one Slint picks for Windows.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/probe.slint", config).expect("ui/probe.slint");
}
