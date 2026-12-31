//! Edge cases for module docs, constants and comments.
//! Second line of the module docs.

pub fn first() -> u32 {
    1
}

pub const SHORT: u32 = 7;
// Retry budget for the short path.
pub static NAME: &str = "edges";

pub fn second() -> u32 {
    2
}

pub const TABLE: [u32; 10] = [
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
    10,
];

pub fn third() -> u32 {
    3
}

// A note that stands alone,
// long enough to keep,
// because it has three lines.

pub fn fourth() -> u32 {
    4
}

// Short note, skipped.

// Plain comment directly above, so it is attached.
pub fn attached() -> u32 {
    struct Local {
        v: u32,
    }
    Local { v: 2 }.v
}

/// Unix domain sockets.
pub mod uds {
    pub fn bind() -> bool {
        true
    }
}
