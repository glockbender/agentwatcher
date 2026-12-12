//! The agents' own application logos for the widget's rows: the twin of `AgentIcon` in Swift,
//! which borrows each desktop app's icon. A display concern only, as there.
//!
//! Both desktop apps are MSIX packages on Windows. The icon the shell hands out for a package's
//! application sits on a plate of the accent colour, which shows in the corners of Claude's
//! rounded square, and the icon in the main program is a dark knot for Codex, lost on a dark
//! widget. So the logo is read from the package itself: the `altform-unplated` drawing the
//! taskbar puts on a dark background, or `altform-lightunplated` for a light one. Measured on
//! Claude.app 18.35363.2.0, Codex Desktop 26.1201.5006.0 and Windows 10.0.22621.
//!
//! Off Windows only the rules build: which file a manifest names and which variants to try.

use agent_watch_core::AgentSource;

/// The package family and the application in it whose logo stands for `source`: read from the
/// account's Start menu. Measured on Claude.app 18.35363.2.0 and Codex Desktop 26.1201.5006.0.
pub const fn package(source: AgentSource) -> (&'static str, &'static str) {
    match source {
        AgentSource::Claude => ("Claude_pzs8sxrjxfjjc", "Claude"),
        AgentSource::Codex => ("OpenAI.Codex_2p2nqsd0c76g0", "App"),
    }
}

/// The sizes a package may draw its small logo at, in pixels: the target sizes the platform asks
/// packages for.
const TARGET_SIZES: [u32; 15] = [16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 256];

/// The small logo, `Square44x44Logo`, that the manifest gives `application`, as a path inside the
/// package with Windows separators. None when the application or the attribute is not there.
pub fn logo_attribute(manifest: &str, application: &str) -> Option<String> {
    let id = format!("Id=\"{application}\"");
    manifest.split("<Application ").skip(1).find_map(|element| {
        let element = element.split("</Application>").next()?;
        let opening = element.split('>').next()?;
        if !opening.split_whitespace().any(|word| word == id) {
            return None;
        }
        let value = element
            .split("Square44x44Logo=\"")
            .nth(1)?
            .split('"')
            .next()?;
        (!value.is_empty()).then(|| value.replace('/', "\\"))
    })
}

/// The unplated drawings of `logo` to try for a picture `pixels` wide, best first: the smallest
/// drawn at least that size, then the larger ones, then the smaller ones from the largest down —
/// a drawing is better shrunk than grown. `dark` picks the drawing for a dark background.
pub fn unplated_candidates(logo: &str, dark: bool, pixels: u32) -> Vec<String> {
    let (stem, extension) = logo.rsplit_once('.').unwrap_or((logo, "png"));
    let form = if dark { "unplated" } else { "lightunplated" };
    let larger = TARGET_SIZES.iter().filter(|&&size| size >= pixels);
    let smaller = TARGET_SIZES.iter().rev().filter(|&&size| size < pixels);
    larger
        .chain(smaller)
        .map(|size| format!("{stem}.targetsize-{size}_altform-{form}.{extension}"))
        .collect()
}

/// The file of `source`'s unplated logo for a picture `pixels` wide on a dark or light
/// background, or none when the account has not installed the app or its package draws none.
#[cfg(windows)]
pub fn logo_file(source: AgentSource, dark: bool, pixels: u32) -> Option<std::path::PathBuf> {
    let (family, application) = package(source);
    let folder = crate::system::package_folder(family)?;
    let manifest = std::fs::read_to_string(folder.join("AppxManifest.xml")).ok()?;
    let logo = logo_attribute(&manifest, application)?;
    unplated_candidates(&logo, dark, pixels)
        .into_iter()
        .map(|name| folder.join(name))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"<Package><Applications>
  <Application Id="Helper" Executable="app\helper.exe">
    <uap:VisualElements DisplayName="Helper" Square44x44Logo="Assets\Helper.png" />
  </Application>
  <Application Id="App" Executable="app/ChatGPT.exe" EntryPoint="Windows.FullTrustApplication">
    <uap:VisualElements DisplayName="Codex" Square150x150Logo="assets/Square150x150Logo.png"
      Square44x44Logo="assets/Square44x44Logo.png" BackgroundColor="transparent" />
  </Application>
</Applications></Package>"#;

    #[test]
    fn the_manifest_names_the_logo_of_the_application_asked_for() {
        assert_eq!(
            logo_attribute(MANIFEST, "App").as_deref(),
            Some("assets\\Square44x44Logo.png")
        );
        assert_eq!(
            logo_attribute(MANIFEST, "Helper").as_deref(),
            Some("Assets\\Helper.png")
        );
        assert_eq!(logo_attribute(MANIFEST, "Claude"), None);
        // An identifier is matched whole: `App` is not the start of `AppHost`.
        assert_eq!(
            logo_attribute(&MANIFEST.replace("Id=\"App\"", "Id=\"AppHost\""), "App"),
            None
        );
    }

    #[test]
    fn the_nearest_drawing_at_least_as_large_comes_first() {
        let candidates = unplated_candidates("Assets\\Square44x44Logo.png", true, 23);
        assert_eq!(
            candidates.first().map(String::as_str),
            Some("Assets\\Square44x44Logo.targetsize-24_altform-unplated.png")
        );
        assert_eq!(
            candidates.last().map(String::as_str),
            Some("Assets\\Square44x44Logo.targetsize-16_altform-unplated.png")
        );
        assert_eq!(candidates.len(), TARGET_SIZES.len());
        let light = unplated_candidates("Assets\\Square44x44Logo.png", false, 300);
        assert_eq!(
            light.first().map(String::as_str),
            Some("Assets\\Square44x44Logo.targetsize-256_altform-lightunplated.png")
        );
    }
}
