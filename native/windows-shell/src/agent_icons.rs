//! The agents' logos as the rows draw them, read once per agent, background and size: Swift's
//! `AgentIcon` keeps its images by source and size for the same reason, a row asks for the icon at
//! every refresh. Which file is read is `agent_watch_windows::agent_icon`'s.

use std::collections::HashMap;

use agent_watch_core::wire::AgentSource;
use agent_watch_windows::agent_icon::logo_file;

/// How wide the logo is drawn, in logical pixels: Swift's `agentIconSize`.
pub const LOGICAL_SIZE: f32 = 15.0;

/// How many pixels wide a logo is drawn on a screen of scale `screen` in a widget at size
/// `size`: read anew from the package at that width, not stretched, so a larger widget's logo is
/// as sharp as the standard one's.
pub fn pixels(screen: f32, size: f64) -> u32 {
    let logical = f64::from(LOGICAL_SIZE) * size * f64::from(screen);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a logo of fifteen logical pixels at a size on offer and a screen's scale"
    )]
    let pixels = logical.round().max(1.0) as u32;
    pixels
}

#[derive(Default)]
pub struct AgentIcons {
    /// `None` for an agent whose app is not installed, so a missing app is asked about once.
    images: HashMap<(bool, bool, u32), Option<slint::Image>>,
}

impl AgentIcons {
    /// `source`'s logo for a dark or light background, drawn `pixels` wide, or an empty image when
    /// its app is not installed or its logo cannot be read: the row then draws the brand square.
    pub fn image(&mut self, source: AgentSource, dark: bool, pixels: u32) -> slint::Image {
        let key = (source == AgentSource::Claude, dark, pixels);
        self.images
            .entry(key)
            .or_insert_with(|| {
                logo_file(source, dark, pixels)
                    .and_then(|path| slint::Image::load_from_path(&path).ok())
            })
            .clone()
            .unwrap_or_default()
    }
}
