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

/// Raises `hhea` (and `OS/2` typo metrics when `USE_TYPO_METRICS` is set) for
/// `CBDT`/`CBLC` bitmap fonts whose glyph bitmaps extend past `hhea.ascent` or
/// `hhea.descent`. Without this, `fastframe-emoji` places glyphs at negative
/// `y` inside the cell and clips their tops (common on converted emoji packs).
/// Leaves `sbix` fonts and properly-metriced fonts (such as Noto Color Emoji)
/// untouched.
fn normalize_cbdt_metrics(bytes: &mut [u8]) {
    let read_u16 = |off: usize| -> Option<u16> {
        let slice = bytes.get(off..off.checked_add(2)?)?;
        Some(u16::from_be_bytes([slice[0], slice[1]]))
    };
    let read_i16 = |off: usize| -> Option<i16> {
        let slice = bytes.get(off..off.checked_add(2)?)?;
        Some(i16::from_be_bytes([slice[0], slice[1]]))
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let slice = bytes.get(off..off.checked_add(4)?)?;
        Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };

    let Some(sig) = bytes.get(0..4) else { return };
    if sig != [0x00, 0x01, 0x00, 0x00] && sig != b"OTTO" {
        return;
    }
    let Some(num_tables) = read_u16(4).map(usize::from) else {
        return;
    };

    #[derive(Clone, Copy)]
    struct Table {
        dir_off: usize,
        off: usize,
        len: usize,
    }
    let mut head = None;
    let mut hhea = None;
    let mut os2 = None;
    let mut cblc = None;
    let mut cbdt = None;
    for i in 0..num_tables {
        let Some(dir_off) = 12usize.checked_add(i.checked_mul(16).unwrap_or(usize::MAX)) else {
            return;
        };
        let Some(tag) = bytes.get(dir_off..dir_off + 4) else {
            return;
        };
        let (Some(off), Some(len)) = (
            read_u32(dir_off + 8).map(|v| v as usize),
            read_u32(dir_off + 12).map(|v| v as usize),
        ) else {
            return;
        };
        if off.checked_add(len).is_none_or(|end| end > bytes.len()) {
            return;
        }
        let table = Table { dir_off, off, len };
        match tag {
            b"sbix" => return,
            b"head" => head = Some(table),
            b"hhea" => hhea = Some(table),
            b"OS/2" => os2 = Some(table),
            b"CBLC" => cblc = Some(table),
            b"CBDT" => cbdt = Some(table),
            _ => {}
        }
    }
    let (Some(head), Some(hhea), Some(cblc), Some(cbdt)) = (head, hhea, cblc, cbdt) else {
        return;
    };
    if head.len < 20 || hhea.len < 8 || cblc.len < 8 {
        return;
    }
    let Some(upem) = read_u16(head.off + 18).filter(|&v| v > 0) else {
        return;
    };
    let (Some(hhea_asc), Some(hhea_desc)) = (read_i16(hhea.off + 4), read_i16(hhea.off + 6))
    else {
        return;
    };

    // Pick the CBLC strike closest to fastframe-emoji's 72 px texture height.
    let Some(num_strikes) = read_u32(cblc.off + 4).map(|v| v as usize) else {
        return;
    };
    let target_ppem = 72u8;
    let mut best_strike = None;
    for i in 0..num_strikes {
        let Some(strike_off) = cblc.off.checked_add(8).and_then(|o| o.checked_add(i * 48)) else {
            break;
        };
        if strike_off + 48 > cblc.off + cblc.len {
            break;
        }
        let ppem_y = bytes[strike_off + 45];
        if ppem_y == 0 {
            continue;
        }
        let dist = ppem_y.abs_diff(target_ppem);
        if best_strike.is_none_or(|(best_d, best_p, _)| {
            dist < best_d || (dist == best_d && ppem_y > best_p)
        }) {
            best_strike = Some((dist, ppem_y, strike_off));
        }
    }
    let Some((_, ppem_y, strike_off)) = best_strike else {
        return;
    };
    let (Some(idx_array_rel), Some(num_subtables)) = (
        read_u32(strike_off).map(|v| v as usize),
        read_u32(strike_off + 8).map(|v| v as usize),
    ) else {
        return;
    };
    let Some(idx_array_off) = cblc.off.checked_add(idx_array_rel) else {
        return;
    };
    let cblc_end = cblc.off + cblc.len;
    let cbdt_end = cbdt.off + cbdt.len;
    let mut max_top = f32::NEG_INFINITY;
    let mut min_bot = f32::INFINITY;
    let mut seen = false;
    let mut record = |height: u8, bearing_y: i8| {
        if height == 0 {
            return;
        }
        let top = f32::from(bearing_y);
        let bot = top - f32::from(height);
        max_top = max_top.max(top);
        min_bot = min_bot.min(bot);
        seen = true;
    };
    for s in 0..num_subtables {
        let Some(entry_off) = idx_array_off.checked_add(s * 8) else {
            break;
        };
        if entry_off + 8 > cblc_end {
            break;
        }
        let (Some(first), Some(last), Some(add_off)) = (
            read_u16(entry_off).map(usize::from),
            read_u16(entry_off + 2).map(usize::from),
            read_u32(entry_off + 4).map(|v| v as usize),
        ) else {
            continue;
        };
        if last < first {
            continue;
        }
        let Some(sub_off) = idx_array_off.checked_add(add_off) else {
            continue;
        };
        if sub_off + 8 > cblc_end {
            continue;
        }
        let (Some(idx_fmt), Some(img_fmt), Some(img_base)) = (
            read_u16(sub_off),
            read_u16(sub_off + 2),
            read_u32(sub_off + 4).map(|v| v as usize),
        ) else {
            continue;
        };
        if !matches!(img_fmt, 17 | 18) {
            continue;
        }
        let count = last - first + 1;
        match idx_fmt {
            1 => {
                let offs_base = sub_off + 8;
                if offs_base + (count + 1) * 4 > cblc_end {
                    continue;
                }
                for g in 0..count {
                    let (Some(o1), Some(o2)) = (
                        read_u32(offs_base + g * 4).map(|v| v as usize),
                        read_u32(offs_base + (g + 1) * 4).map(|v| v as usize),
                    ) else {
                        break;
                    };
                    if o1 >= o2 {
                        continue;
                    }
                    let Some(glyph_off) = cbdt
                        .off
                        .checked_add(img_base)
                        .and_then(|o| o.checked_add(o1))
                    else {
                        continue;
                    };
                    if glyph_off + 4 > cbdt_end {
                        continue;
                    }
                    record(bytes[glyph_off], bytes[glyph_off + 3] as i8);
                }
            }
            2 => {
                if sub_off + 16 > cblc_end {
                    continue;
                }
                record(bytes[sub_off + 12], bytes[sub_off + 15] as i8);
            }
            3 => {
                let offs_base = sub_off + 8;
                if offs_base + (count + 1) * 2 > cblc_end {
                    continue;
                }
                for g in 0..count {
                    let (Some(o1), Some(o2)) = (
                        read_u16(offs_base + g * 2).map(usize::from),
                        read_u16(offs_base + (g + 1) * 2).map(usize::from),
                    ) else {
                        break;
                    };
                    if o1 >= o2 {
                        continue;
                    }
                    let Some(glyph_off) = cbdt
                        .off
                        .checked_add(img_base)
                        .and_then(|o| o.checked_add(o1))
                    else {
                        continue;
                    };
                    if glyph_off + 4 > cbdt_end {
                        continue;
                    }
                    record(bytes[glyph_off], bytes[glyph_off + 3] as i8);
                }
            }
            _ => {}
        }
    }
    if !seen {
        return;
    }
    let scale = f32::from(upem) / f32::from(ppem_y);
    let needed_asc = (max_top * scale)
        .ceil()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    let needed_desc = (min_bot * scale)
        .floor()
        .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    if needed_asc <= hhea_asc && needed_desc >= hhea_desc {
        return;
    }
    let patch_os2 = os2.filter(|table| {
        table.len >= 72 && read_u16(table.off + 62).is_some_and(|fs| fs & 0x0080 != 0)
    });
    // Patch a 4-byte-aligned `[asc, desc]` pair and update checksums in O(1).
    let patch_pair = |bytes: &mut [u8], table: Table, rel: usize, asc: i16, desc: i16| {
        let pos = table.off + rel;
        let head_adj_pos = head.off + 8;
        let new_bytes = [
            asc.to_be_bytes()[0],
            asc.to_be_bytes()[1],
            desc.to_be_bytes()[0],
            desc.to_be_bytes()[1],
        ];
        if pos + 4 > bytes.len()
            || table.dir_off + 8 > bytes.len()
            || head_adj_pos + 4 > bytes.len()
        {
            return;
        }
        let old_word = u32::from_be_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]);
        let new_word = u32::from_be_bytes(new_bytes);
        bytes[pos..pos + 4].copy_from_slice(&new_bytes);
        if table.off % 4 == 0 && rel % 4 == 0 && head.off % 4 == 0 {
            let delta = new_word.wrapping_sub(old_word);
            let old_csum = u32::from_be_bytes([
                bytes[table.dir_off + 4],
                bytes[table.dir_off + 5],
                bytes[table.dir_off + 6],
                bytes[table.dir_off + 7],
            ]);
            bytes[table.dir_off + 4..table.dir_off + 8]
                .copy_from_slice(&old_csum.wrapping_add(delta).to_be_bytes());
            let old_adj = u32::from_be_bytes([
                bytes[head_adj_pos],
                bytes[head_adj_pos + 1],
                bytes[head_adj_pos + 2],
                bytes[head_adj_pos + 3],
            ]);
            bytes[head_adj_pos..head_adj_pos + 4]
                .copy_from_slice(&old_adj.wrapping_sub(delta).wrapping_sub(delta).to_be_bytes());
        }
    };
    patch_pair(bytes, hhea, 4, needed_asc, needed_desc);
    if let Some(os2) = patch_os2 {
        patch_pair(bytes, os2, 68, needed_asc, needed_desc);
    }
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
        let setup = if let Some(mut bytes) = bytes {
            normalize_cbdt_metrics(&mut bytes);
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

    #[test]
    fn cbdt_metrics_expand_clipped_hhea_and_keep_valid_or_sbix_fonts_unchanged() {
        let build = |ascent: i16, descent: i16, include_sbix: bool| -> Vec<u8> {
            let mut tags: Vec<([u8; 4], Vec<u8>)> = vec![
                (*b"head", {
                    let mut t = vec![0u8; 54];
                    t[18..20].copy_from_slice(&2048u16.to_be_bytes());
                    t
                }),
                (*b"hhea", {
                    let mut t = vec![0u8; 36];
                    t[4..6].copy_from_slice(&ascent.to_be_bytes());
                    t[6..8].copy_from_slice(&descent.to_be_bytes());
                    t
                }),
                (*b"CBLC", {
                    // Header (8) + 1 strike (48) + 1 subtable entry (8)
                    // + fmt 1 header (8) + 2 u32 offsets (8) = 80 bytes.
                    let mut t = vec![0u8; 80];
                    t[4..8].copy_from_slice(&1u32.to_be_bytes()); // numStrikes
                    t[8..12].copy_from_slice(&56u32.to_be_bytes()); // indexSubTableArrayOffset
                    t[16..20].copy_from_slice(&1u32.to_be_bytes()); // numSubTables
                    t[8 + 45] = 72; // ppemY
                    t[56..58].copy_from_slice(&1u16.to_be_bytes()); // firstGlyph
                    t[58..60].copy_from_slice(&1u16.to_be_bytes()); // lastGlyph
                    t[60..64].copy_from_slice(&8u32.to_be_bytes()); // additionalOffset
                    t[64..66].copy_from_slice(&1u16.to_be_bytes()); // indexFormat = 1
                    t[66..68].copy_from_slice(&17u16.to_be_bytes()); // imageFormat = 17
                    t[76..80].copy_from_slice(&5u32.to_be_bytes()); // end offset
                    t
                }),
                (*b"CBDT", vec![72, 72, 0, 66i8 as u8, 72, 0, 0, 0]),
            ];
            if include_sbix {
                tags.push((*b"sbix", vec![0u8; 8]));
            }
            let mut out = vec![0u8; 12 + tags.len() * 16];
            out[0..4].copy_from_slice(&[0x00, 0x01, 0x00, 0x00]);
            out[4..6].copy_from_slice(&(tags.len() as u16).to_be_bytes());
            for (i, (tag, data)) in tags.iter().enumerate() {
                while out.len() % 4 != 0 {
                    out.push(0);
                }
                let off = out.len() as u32;
                out.extend_from_slice(data);
                let dir = 12 + i * 16;
                out[dir..dir + 4].copy_from_slice(tag);
                out[dir + 8..dir + 12].copy_from_slice(&off.to_be_bytes());
                out[dir + 12..dir + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
            }
            out
        };

        let mut clipped = build(1491, -431, false);
        let hhea_off = u32::from_be_bytes(clipped[12 + 16 + 8..12 + 16 + 12].try_into().unwrap()) as usize;
        normalize_cbdt_metrics(&mut clipped);
        let asc = i16::from_be_bytes([clipped[hhea_off + 4], clipped[hhea_off + 5]]);
        let desc = i16::from_be_bytes([clipped[hhea_off + 6], clipped[hhea_off + 7]]);
        assert_eq!((asc, desc), (1878, -171));

        let valid = build(1900, -500, false);
        let mut valid_out = valid.clone();
        normalize_cbdt_metrics(&mut valid_out);
        assert_eq!(valid_out, valid);

        let sbix = build(1491, -431, true);
        let mut sbix_out = sbix.clone();
        normalize_cbdt_metrics(&mut sbix_out);
        assert_eq!(sbix_out, sbix);
    }
}
