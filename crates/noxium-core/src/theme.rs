//! Centralized visual tokens. The renderer consumes these values; it does not own the brand.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub background: Rgb,
    pub surface: Rgb,
    pub elevated: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    pub danger: Rgb,
}

pub const NOXIUM_DARK: Theme = Theme {
    background: Rgb(9, 9, 12),
    surface: Rgb(17, 17, 23),
    elevated: Rgb(26, 26, 34),
    text: Rgb(245, 245, 248),
    muted: Rgb(145, 145, 158),
    accent: Rgb(255, 20, 94),
    danger: Rgb(255, 77, 89),
};
