//! Local per-chat wallpaper and bubble colour overrides stored in `archive.db`.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::{OptionalExtension as _, params};

use super::Archive;
use crate::model::ChatTheme;

fn encode_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn decode_rgb(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

fn row_to_theme(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, ChatTheme)> {
    let chat: String = row.get(0)?;
    let wp_color: Option<String> = row.get(1)?;
    let wp_image: Option<String> = row.get(2)?;
    let doodles: Option<i64> = row.get(3)?;
    let dim: Option<f64> = row.get(4)?;
    let bubble_out: Option<String> = row.get(5)?;
    let bubble_in: Option<String> = row.get(6)?;
    let accent: Option<String> = row.get(7)?;
    Ok((
        chat,
        ChatTheme {
            wallpaper_color: wp_color.as_deref().and_then(decode_rgb),
            wallpaper_image: wp_image.filter(|s| !s.is_empty()).map(PathBuf::from),
            doodles: doodles.map(|v| v != 0),
            dim: dim.map(|v| (v as f32).clamp(0.0, 0.8)),
            bubble_out: bubble_out.as_deref().and_then(decode_rgb),
            bubble_in: bubble_in.as_deref().and_then(decode_rgb),
            accent: accent.as_deref().and_then(decode_rgb),
        },
    ))
}

impl Archive {
    /// Loads every saved per-chat theme override for this account.
    pub fn chat_themes(&self) -> Result<HashMap<String, ChatTheme>> {
        let mut stmt = self.connection.prepare(
            "SELECT chat, wallpaper_color, wallpaper_image, doodles, dim, bubble_out, bubble_in, accent
             FROM chat_themes",
        )?;
        let rows = stmt.query_map([], row_to_theme)?;
        let mut out = HashMap::new();
        for row in rows {
            let (chat, theme) = row?;
            if !theme.is_empty() {
                out.insert(chat, theme);
            }
        }
        Ok(out)
    }

    /// Loads the saved per-chat theme override for one chat, if any.
    pub fn chat_theme(&self, chat: &str) -> Result<Option<ChatTheme>> {
        let found = self
            .connection
            .query_row(
                "SELECT chat, wallpaper_color, wallpaper_image, doodles, dim, bubble_out, bubble_in, accent
                 FROM chat_themes
                 WHERE chat = ?1",
                params![chat],
                row_to_theme,
            )
            .optional()?;
        Ok(found.map(|(_, theme)| theme).filter(|t| !t.is_empty()))
    }

    /// Saves or clears a chat's custom theme override.
    pub fn set_chat_theme(&self, chat: &str, theme: &ChatTheme) -> Result<()> {
        if theme.is_empty() {
            return self.delete_chat_theme(chat);
        }
        self.connection.execute(
            "INSERT INTO chat_themes (chat, wallpaper_color, wallpaper_image, doodles, dim, bubble_out, bubble_in, accent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(chat) DO UPDATE SET
                 wallpaper_color = excluded.wallpaper_color,
                 wallpaper_image = excluded.wallpaper_image,
                 doodles = excluded.doodles,
                 dim = excluded.dim,
                 bubble_out = excluded.bubble_out,
                 bubble_in = excluded.bubble_in,
                 accent = excluded.accent",
            params![
                chat,
                theme.wallpaper_color.map(encode_rgb),
                theme
                    .wallpaper_image
                    .as_ref()
                    .and_then(|p| p.to_str())
                    .filter(|s| !s.is_empty()),
                theme.doodles.map(|v| if v { 1_i64 } else { 0_i64 }),
                theme.dim.map(|v| f64::from(v.clamp(0.0, 0.8))),
                theme.bubble_out.map(encode_rgb),
                theme.bubble_in.map(encode_rgb),
                theme.accent.map(encode_rgb),
            ],
        )?;
        Ok(())
    }

    /// Removes any saved theme override for `chat`.
    pub fn delete_chat_theme(&self, chat: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM chat_themes WHERE chat = ?1", params![chat])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_archive() -> Archive {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.db");
        let archive = Archive::open(&path).unwrap();
        std::mem::forget(dir);
        archive
    }

    #[test]
    fn roundtrips_per_chat_themes_and_deletes_empty() {
        let archive = test_archive();
        let chat = "628123456789@s.whatsapp.net";
        assert!(archive.chat_theme(chat).unwrap().is_none());

        let theme = ChatTheme {
            wallpaper_color: Some([0x16, 0x11, 0x24]),
            wallpaper_image: None,
            doodles: Some(true),
            dim: Some(0.25),
            bubble_out: Some([0x4c, 0x1d, 0x95]),
            bubble_in: Some([0x26, 0x1e, 0x38]),
            accent: Some([0xa7, 0x8b, 0xfa]),
        };
        archive.set_chat_theme(chat, &theme).unwrap();

        let loaded = archive.chat_theme(chat).unwrap().expect("saved theme");
        assert_eq!(loaded, theme);
        assert_eq!(archive.chat_themes().unwrap().len(), 1);

        archive.set_chat_theme(chat, &ChatTheme::default()).unwrap();
        assert!(archive.chat_theme(chat).unwrap().is_none());
        assert!(archive.chat_themes().unwrap().is_empty());
    }
}
