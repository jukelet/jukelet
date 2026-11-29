use core::fmt;
use harfrust::Font;

/// The fonts of a render profile (ADR 0022).
///
/// Labels are set in the text font and emoji icons in the emoji font. The fonts are a build input of the host:
/// Full and Lite bundle complete fonts, Embedded bundles subsets. The data must live as long as the program,
/// which is what `include_bytes!` and a font in flash give.
pub struct FontSet {
    pub(crate) text: Font,
    pub(crate) emoji: Font,
}

impl FontSet {
    /// Reads a TrueType or OpenType font for text and one for emoji.
    pub fn new(text: &'static [u8], emoji: &'static [u8]) -> Result<Self, FontError> {
        Ok(Self {
            text: Font::new(text, 0).ok_or(FontError::Text)?,
            emoji: Font::new(emoji, 0).ok_or(FontError::Emoji)?,
        })
    }

    /// Noto Sans and the monochrome Noto Emoji from this crate's `fonts` folder; see its README for their
    /// versions and licence.
    #[cfg(feature = "bundled-fonts")]
    pub fn bundled() -> Self {
        Self::new(
            include_bytes!("../fonts/NotoSans-Regular.ttf"),
            include_bytes!("../fonts/NotoEmoji[wght].ttf"),
        )
        .expect("the bundled fonts are readable; the reference-image tests draw with them")
    }
}

/// The data given as a font is not a font the renderer can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontError {
    Text,
    Emoji,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "the text font is not a readable TrueType or OpenType font",
            Self::Emoji => "the emoji font is not a readable TrueType or OpenType font",
        })
    }
}

impl core::error::Error for FontError {}
