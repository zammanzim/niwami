//! Local colour fonts. The renderer and its texture caches last until quit,
//! so replacing a file never changes the bytes used by an open window.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};

use crate::settings::EmojiStyle;

const LIMIT: u64 = 512 * 1024 * 1024;
const INVALID: &str = "Choose a colour emoji font in TTF, TTC or OTF format.";
const OPEN_FAILED: &str = "Could not read the emoji font.";
const SAVE_FAILED: &str = "Could not save the emoji font.";

fn file(state: &Path, style: EmojiStyle) -> PathBuf {
    let name = match style {
        EmojiStyle::Apple => "apple.font",
        EmojiStyle::Custom => "custom.font",
        _ => unreachable!("only imported styles have a file"),
    };
    state.join("emoji").join(name)
}

/// Check the first face, the one fastframe opens even in a collection.
fn validate(bytes: &[u8], style: EmojiStyle) -> Result<(), &'static str> {
    use skrifa::{FontRef, MetadataProvider, bitmap::BitmapData, instance::Size, string::StringId};
    let font = FontRef::from_index(bytes, 0).map_err(|_| INVALID)?;
    let face = font.charmap().map('\u{1f600}').ok_or(INVALID)?;
    let bitmap = font
        .bitmap_strikes()
        .glyph_for_size(Size::new(64.0), face)
        .is_some_and(|bitmap| !matches!(bitmap.data, BitmapData::Mask(_)));
    if !bitmap && font.color_glyphs().get(face).is_none() {
        return Err(INVALID);
    }
    if style == EmojiStyle::Apple
        && ![
            StringId::FAMILY_NAME,
            StringId::TYPOGRAPHIC_FAMILY_NAME,
            StringId::FULL_NAME,
        ]
        .into_iter()
        .any(|id| {
            font.localized_strings(id)
                .any(|name| name.to_string().eq_ignore_ascii_case("Apple Color Emoji"))
        })
    {
        return Err("Choose Apple Color Emoji, or use Custom for another font.");
    }
    Ok(())
}

fn read(path: &Path, style: EmojiStyle) -> Result<Vec<u8>, &'static str> {
    let source = std::fs::File::open(path).map_err(|_| OPEN_FAILED)?;
    let info = source.metadata().map_err(|_| OPEN_FAILED)?;
    if !info.is_file() || info.len() > LIMIT {
        return Err("Choose a font file up to 512 MB.");
    }
    // Reserve the extra byte for the EOF check without growing a large font.
    let mut bytes = Vec::with_capacity(info.len() as usize + 1);
    source
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OPEN_FAILED)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Choose a font file up to 512 MB.");
    }
    validate(&bytes, style)?;
    Ok(bytes)
}

fn import(source: &Path, state: &Path, style: EmojiStyle) -> Result<(), &'static str> {
    let bytes = read(source, style)?;
    fastframe_file::write_private(&file(state, style), &bytes).map_err(|_| SAVE_FAILED)
}

/// Only one imported file can ever be resident. The static storage gives
/// fastframe the lifetime it needs without leaking a buffer per selection.
pub(super) fn install(style: EmojiStyle, bytes: Option<Vec<u8>>) -> EmojiStyle {
    static ACTIVE: OnceLock<EmojiStyle> = OnceLock::new();
    static LOCAL: OnceLock<Vec<u8>> = OnceLock::new();
    *ACTIVE.get_or_init(|| {
        let defaults = fastframe_emoji::EmojiSetup::default()
            .bundled(super::BUNDLED)
            .synchronous(cfg!(any(test, feature = "demo")));
        let setup = if let Some(bytes) = bytes {
            let local = defaults
                .clone()
                .system(false)
                .bundled(LOCAL.get_or_init(|| bytes));
            if !local
                .load()
                .render("\u{1f600}", 48)
                .is_some_and(|picture| picture.has_colour())
            {
                defaults.install();
                return EmojiStyle::System;
            }
            local
        } else if style.needs_file() {
            defaults.install();
            return EmojiStyle::System;
        } else {
            defaults.system(style != EmojiStyle::Google)
        };
        setup.install();
        style
    })
}

type Picked = Result<Option<EmojiStyle>, &'static str>;

#[derive(Default)]
pub(crate) struct Fonts {
    active: EmojiStyle,
    replaced_active: bool,
    apple: bool,
    custom: bool,
    pending: Option<mpsc::Receiver<Picked>>,
}

impl Fonts {
    /// Only the real client installs saved fonts. Headless runs use the
    /// default setup and never inspect a person's fonts.
    pub fn start(state: &Path, style: EmojiStyle) -> Self {
        let bytes = if style.needs_file() {
            read(&file(state, style), style).ok()
        } else {
            None
        };
        let active = install(style, bytes);
        let present = |choice| {
            if choice == style {
                active == choice
            } else {
                file(state, choice).is_file()
            }
        };
        Self {
            active,
            apple: present(EmojiStyle::Apple),
            custom: present(EmojiStyle::Custom),
            ..Self::default()
        }
    }

    pub fn ready(&self, style: EmojiStyle) -> bool {
        match style {
            EmojiStyle::Apple => !style.needs_file() || self.apple,
            EmojiStyle::Custom => self.custom,
            _ => true,
        }
    }

    pub fn needs_restart(&self, style: EmojiStyle) -> bool {
        self.active != style || self.replaced_active
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn pick(
        &mut self,
        state: PathBuf,
        style: EmojiStyle,
        waker: crate::backend::Waker,
        locale: crate::i18n::Locale,
    ) -> Result<(), &'static str> {
        if self.busy() || !style.needs_file() {
            return Ok(());
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("emoji-import".into())
            .spawn(move || {
                let title = if style == EmojiStyle::Apple {
                    crate::i18n::gettext(locale, "Choose Apple Color Emoji")
                } else {
                    crate::i18n::gettext(locale, "Choose a colour emoji font")
                };
                let result = rfd::FileDialog::new()
                    .set_title(title)
                    .add_filter("TTF, TTC, OTF", &["ttf", "ttc", "otf"])
                    .pick_file()
                    .map(|source| import(&source, &state, style).map(|()| style))
                    .transpose();
                let _ = tx.send(result);
                waker.wake();
            })
            .map_err(|_| "Could not open the font picker.")?;
        self.pending = Some(rx);
        Ok(())
    }

    pub fn poll(&mut self) -> Picked {
        let Some(rx) = &self.pending else {
            return Ok(None);
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(OPEN_FAILED),
        };
        self.pending = None;
        if let Ok(Some(style)) = result {
            self.replaced_active |= style == self.active;
            if style == EmojiStyle::Apple {
                self.apple = true;
            } else {
                self.custom = true;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_checks_the_font_before_replacing_the_local_copy() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("local.ttf");
        let state = root.path().join("state");
        let custom = EmojiStyle::Custom;
        std::fs::write(&source, super::super::BUNDLED).unwrap();
        assert!(import(&source, &state, EmojiStyle::Apple).is_err());
        assert!(!file(&state, EmojiStyle::Apple).exists());
        import(&source, &state, custom).unwrap();
        std::fs::write(&source, b"bad replacement").unwrap();
        assert!(import(&source, &state, custom).is_err());
        std::fs::remove_file(&source).unwrap();
        assert!(read(&file(&state, custom), custom).unwrap() == super::super::BUNDLED);
    }

    #[test]
    fn cancelled_or_failed_picks_do_not_change_the_active_style() {
        let mut fonts = Fonts::default();
        for result in [Ok(None), Err(INVALID)] {
            let (tx, rx) = mpsc::channel();
            fonts.pending = Some(rx);
            tx.send(result).unwrap();
            assert_eq!(fonts.poll(), result);
            assert!(!fonts.busy());
            assert!(!fonts.ready(EmojiStyle::Custom));
            assert!(!fonts.needs_restart(EmojiStyle::System));
        }
    }

    #[test]
    fn replacing_an_active_font_requires_a_restart_even_with_the_same_style() {
        let (tx, rx) = mpsc::channel();
        let mut fonts = Fonts {
            active: EmojiStyle::Custom,
            custom: true,
            pending: Some(rx),
            ..Fonts::default()
        };
        assert!(!fonts.needs_restart(EmojiStyle::Custom));
        tx.send(Ok(Some(EmojiStyle::Custom))).unwrap();
        assert_eq!(fonts.poll(), Ok(Some(EmojiStyle::Custom)));
        assert!(fonts.ready(EmojiStyle::Custom));
        assert!(fonts.needs_restart(EmojiStyle::Custom));
    }
}
