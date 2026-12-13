//! Where the Windows app keeps its own files, as a name: the folder both the app and the hook
//! sender spell before the sender hashes it into the channel's pipe (ADR-0036). One spelling, so
//! the app listens where the hooks send.
//!
//! The folder of the macOS app is the Swift app's and the sender's `app_folder`: it is drawn from
//! the account's home and the bundle, not from the environment alone.

/// `AgentWatch` in the folder `APPDATA` names, or in `AGENT_WATCH_SUPPORT_DIR` when `debug`,
/// from the values `variable` gives. A release build ignores `AGENT_WATCH_SUPPORT_DIR`, for the
/// Swift app's reason: a stray value in somebody's environment would send every hook somewhere
/// nobody listens. An empty value is no value; a trailing separator is not doubled.
pub fn support_folder_in(variable: impl Fn(&str) -> Option<String>, debug: bool) -> Option<String> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let enclosing = debug
        .then(|| set("AGENT_WATCH_SUPPORT_DIR"))
        .flatten()
        .or_else(|| set("APPDATA"))?;
    Some(format!(
        r"{}\AgentWatch",
        enclosing.trim_end_matches(['\\', '/'])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_agent_watch_in_appdata_or_in_the_debug_folder() {
        let environment = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| (*value).to_owned())
            }
        };
        let both = environment(&[
            ("APPDATA", r"C:\Users\Me\AppData\Roaming\"),
            ("AGENT_WATCH_SUPPORT_DIR", "C:/scratch/"),
        ]);
        assert_eq!(
            support_folder_in(both, false).as_deref(),
            Some(r"C:\Users\Me\AppData\Roaming\AgentWatch")
        );
        assert_eq!(
            support_folder_in(both, true).as_deref(),
            Some(r"C:/scratch\AgentWatch")
        );
        let empty_debug = environment(&[("APPDATA", "D:\\A"), ("AGENT_WATCH_SUPPORT_DIR", "")]);
        assert_eq!(
            support_folder_in(empty_debug, true).as_deref(),
            Some(r"D:\A\AgentWatch")
        );
        for debug in [false, true] {
            assert_eq!(support_folder_in(environment(&[]), debug), None);
            assert_eq!(
                support_folder_in(environment(&[("APPDATA", "")]), debug),
                None
            );
        }
    }
}
