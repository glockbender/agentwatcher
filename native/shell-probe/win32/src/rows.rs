//! The invented sessions both variants draw. The same list lives in the Slint variant.

pub struct Row {
    pub elapsed: &'static str,
    /// 0xRRGGBB
    pub lamp: u32,
    /// The lamp is drawn as a ring, not a disc.
    pub hollow: bool,
    pub title: &'static str,
    pub extras: &'static str,
}

pub const ROWS: [Row; 7] = [
    Row {
        elapsed: "1m",
        lamp: 0xF2A33A,
        hollow: false,
        title: "Review the release notes",
        extras: "",
    },
    Row {
        elapsed: "6m",
        lamp: 0xE5534B,
        hollow: false,
        title: "Refactor the ingress",
        extras: "",
    },
    Row {
        elapsed: "12s",
        lamp: 0x7EE35F,
        hollow: false,
        title: "Fix the flaky login test",
        extras: "1  1  82k",
    },
    Row {
        elapsed: "30s",
        lamp: 0x5FE3E0,
        hollow: false,
        title: "Plan the search index",
        extras: "",
    },
    Row {
        elapsed: "2m",
        lamp: 0x8EC5E0,
        hollow: false,
        title: "Migrate billing to v2",
        extras: "1",
    },
    Row {
        elapsed: "4m",
        lamp: 0xD0D0D0,
        hollow: false,
        title: "Update dependencies",
        extras: "63%",
    },
    Row {
        elapsed: "1h",
        lamp: 0xB0857A,
        hollow: true,
        title: "Tidy the changelog",
        extras: "",
    },
];

pub const FOOTER: &str = "Claude  \u{b7}  5h 23% till 07:46  \u{b7}  7d 41% till Tue";

pub const SUMMARY: &str = "4 working \u{b7} 2 waiting \u{b7} 1 idle";
