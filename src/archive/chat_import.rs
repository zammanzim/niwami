//! Local WhatsApp `.txt` export import and merge into an existing chat.
//!
//! Uses only local storage and deterministic SHA-256 IDs so re-importing the
//! same file never duplicates messages, and never logs message contents.

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use rusqlite::params;
use sha2::{Digest, Sha256};

use super::{Archive, Batch};
use crate::model::{Content, Delivery, Message};

/// Maximum export file size allowed for local import (64 MiB).
pub const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;

/// One message parsed from a WhatsApp `.txt` export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedMessage {
    pub timestamp: i64,
    /// `None` denotes a WhatsApp system notice line without a `sender: text` prefix.
    pub sender: Option<String>,
    pub text: String,
    pub is_media: bool,
}

/// Complete parse result of a `.txt` export before merging into SQLite.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedChat {
    pub messages: Vec<ParsedMessage>,
    /// Detected senders sorted by message count descending.
    pub senders: Vec<(String, usize)>,
    pub media_messages: usize,
    pub system_messages: usize,
    pub unrecognized_lines: usize,
}

/// Summary reported after merging parsed messages into the local archive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub imported: u64,
    pub skipped: u64,
    pub system_skipped: u64,
    pub unrecognized: u64,
}

#[derive(Clone, Copy, Debug)]
struct RawHeader<'a> {
    p1: u32,
    p2: u32,
    year: i32,
    hour: i8,
    minute: i8,
    second: i8,
    body: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateOrder {
    MonthDay,
    DayMonth,
}

fn strip_bidi_and_bom(s: &str) -> &str {
    s.trim_start_matches(['\u{FEFF}', '\u{200E}', '\u{200F}'])
}

fn is_ws(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{00A0}' | '\u{202F}' | '\u{2007}' | '\u{2009}')
}

fn normalize_year(raw: &str) -> Option<i32> {
    let yr: i32 = raw.parse().ok()?;
    if raw.len() == 2 {
        Some(if yr >= 70 { 1900 + yr } else { 2000 + yr })
    } else if raw.len() == 4 {
        Some(yr)
    } else {
        None
    }
}

fn parse_header_line(raw_line: &str) -> Option<RawHeader<'_>> {
    let line = strip_bidi_and_bom(raw_line);
    let bracketed = line.starts_with('[');
    let rest = if bracketed { &line[1..] } else { line };

    let (d1, rest) = take_digits(rest, 1, 2)?;
    let rest = rest.strip_prefix('/')?;
    let (d2, rest) = take_digits(rest, 1, 2)?;
    let rest = rest.strip_prefix('/')?;
    let (yr_str, rest) = take_digits(rest, 2, 4)?;
    let year = normalize_year(yr_str)?;
    let rest = rest.strip_prefix(',')?;
    let rest = rest.trim_start_matches(is_ws);

    let (hr_str, rest) = take_digits(rest, 1, 2)?;
    let rest = rest.strip_prefix(':')?;
    let (min_str, rest) = take_digits(rest, 2, 2)?;
    let (sec_str, rest) = if let Some(after_colon) = rest.strip_prefix(':') {
        let (sec, tail) = take_digits(after_colon, 2, 2)?;
        (Some(sec), tail)
    } else {
        (None, rest)
    };

    let rest_ws = rest.trim_start_matches(is_ws);
    let (ampm, rest) = parse_ampm(rest_ws);
    let mut rest = rest.trim_start_matches(is_ws);

    if bracketed {
        rest = rest.strip_prefix(']')?;
        rest = rest.trim_start_matches(is_ws);
    }

    let body = if let Some(after_dash) = rest
        .strip_prefix('-')
        .or_else(|| rest.strip_prefix('–'))
        .or_else(|| rest.strip_prefix('—'))
    {
        if !after_dash.starts_with(is_ws) {
            return None;
        }
        after_dash.trim_start_matches(is_ws)
    } else if bracketed && rest_ws.len() != line.len() {
        rest
    } else {
        return None;
    };

    let p1: u32 = d1.parse().ok()?;
    let p2: u32 = d2.parse().ok()?;
    let mut hour: i32 = hr_str.parse().ok()?;
    let minute: i32 = min_str.parse().ok()?;
    let second: i32 = sec_str.and_then(|s| s.parse().ok()).unwrap_or(0);

    if !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return None;
    }
    match ampm {
        Some(true) => {
            // AM
            if !(1..=12).contains(&hour) {
                return None;
            }
            if hour == 12 {
                hour = 0;
            }
        }
        Some(false) => {
            // PM
            if !(1..=12).contains(&hour) {
                return None;
            }
            if hour != 12 {
                hour += 12;
            }
        }
        None => {
            if !(0..=23).contains(&hour) {
                return None;
            }
        }
    }

    Some(RawHeader {
        p1,
        p2,
        year,
        hour: hour as i8,
        minute: minute as i8,
        second: second as i8,
        body,
    })
}

fn take_digits(s: &str, min: usize, max: usize) -> Option<(&str, &str)> {
    let mut count = 0;
    for (idx, ch) in s.char_indices() {
        if ch.is_ascii_digit() {
            count += 1;
            if count > max {
                return Some((&s[..idx], &s[idx..]));
            }
        } else {
            return if count >= min {
                Some((&s[..idx], &s[idx..]))
            } else {
                None
            };
        }
    }
    if count >= min && count <= max {
        Some((s, ""))
    } else {
        None
    }
}

/// Returns `Some(true)` for AM, `Some(false)` for PM, or `None`.
fn parse_ampm(s: &str) -> (Option<bool>, &str) {
    let lower = s.to_ascii_lowercase();
    for (prefix, is_am) in [
        ("a.m.", true),
        ("p.m.", false),
        ("a.m", true),
        ("p.m", false),
        ("am", true),
        ("pm", false),
    ] {
        if lower.starts_with(prefix) {
            let tail = &s[prefix.len()..];
            let ok = tail.is_empty()
                || tail.starts_with(is_ws)
                || tail.starts_with(']')
                || tail.starts_with('-')
                || tail.starts_with('–')
                || tail.starts_with('—');
            if ok {
                return (Some(is_am), tail);
            }
        }
    }
    (None, s)
}

fn detect_date_order(headers: &[RawHeader<'_>]) -> DateOrder {
    if headers
        .iter()
        .any(|h| h.p1 > 12 && (1..=12).contains(&h.p2))
    {
        DateOrder::DayMonth
    } else {
        DateOrder::MonthDay
    }
}

fn header_timestamp(h: RawHeader<'_>, order: DateOrder, tz: &jiff::tz::TimeZone) -> Option<i64> {
    let (month, day) = match order {
        DateOrder::MonthDay => (h.p1, h.p2),
        DateOrder::DayMonth => (h.p2, h.p1),
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let dt = jiff::civil::DateTime::new(
        h.year as i16,
        month as i8,
        day as i8,
        h.hour,
        h.minute,
        h.second,
        0,
    )
    .ok()?;
    let zoned = dt.to_zoned_datetime(tz.clone()).ok()?;
    Some(zoned.timestamp().as_second())
}

fn split_sender_message(body: &str) -> (Option<String>, String) {
    let cleaned = strip_bidi_and_bom(body);
    if let Some(colon) = cleaned.find(':') {
        let sender = cleaned[..colon].trim();
        let after = cleaned[colon + 1..]
            .strip_prefix(' ')
            .unwrap_or(&cleaned[colon + 1..]);
        if !sender.is_empty() && !sender.contains('\n') {
            return (Some(sender.to_owned()), after.to_owned());
        }
    }
    (None, cleaned.to_owned())
}

fn is_media_omitted(text: &str) -> bool {
    let trimmed = text
        .trim()
        .trim_matches(|c| matches!(c, '\u{200E}' | '\u{200F}' | '\u{FEFF}'))
        .to_ascii_lowercase();
    matches!(
        trimmed.as_str(),
        "<media omitted>"
            | "<media tidak disertakan>"
            | "media omitted"
            | "image omitted"
            | "video omitted"
            | "audio omitted"
            | "document omitted"
            | "sticker omitted"
            | "gif omitted"
    ) || trimmed.ends_with("(file attached)")
        || trimmed.ends_with("(file terlampir)")
}

/// Parses a complete WhatsApp `.txt` chat export into structured messages.
pub fn parse_whatsapp_txt(raw: &str) -> ParsedChat {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    // First pass: collect valid headers so we can auto-detect DD/MM vs MM/DD.
    let mut parsed_headers: Vec<Option<RawHeader<'_>>> = Vec::with_capacity(lines.len());
    let mut all_headers = Vec::new();
    for line in &lines {
        let h = parse_header_line(line);
        if let Some(hdr) = h {
            all_headers.push(hdr);
        }
        parsed_headers.push(h);
    }
    let order = detect_date_order(&all_headers);
    let tz = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);

    let mut result = ParsedChat::default();
    let mut sender_counts: HashMap<String, usize> = HashMap::new();

    for (line, maybe_header) in lines.into_iter().zip(parsed_headers) {
        if let Some(header) = maybe_header
            && let Some(timestamp) = header_timestamp(header, order, &tz)
        {
            let (sender, text) = split_sender_message(header.body);
            let is_media = sender.is_some() && is_media_omitted(&text);
            if let Some(ref s) = sender {
                *sender_counts.entry(s.clone()).or_insert(0) += 1;
            } else {
                result.system_messages += 1;
            }
            if is_media {
                result.media_messages += 1;
            }
            result.messages.push(ParsedMessage {
                timestamp,
                sender,
                text,
                is_media,
            });
        } else if let Some(last) = result.messages.last_mut() {
            if !line.is_empty() || !last.text.is_empty() {
                last.text.push('\n');
                last.text.push_str(line);
            }
        } else if !line.trim().is_empty() {
            result.unrecognized_lines += 1;
        }
    }

    // Trim trailing blank lines on messages caused by trailing newline at EOF.
    for msg in &mut result.messages {
        while msg.text.ends_with('\n') {
            msg.text.pop();
        }
    }

    let mut senders: Vec<(String, usize)> = sender_counts.into_iter().collect();
    senders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    result.senders = senders;
    result
}

fn deterministic_id(chat: &str, msg: &ParsedMessage, occurrence: u32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(chat.as_bytes());
    hasher.update(b"\0");
    hasher.update(msg.timestamp.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(msg.sender.as_deref().unwrap_or("__system__").as_bytes());
    hasher.update(b"\0");
    hasher.update(msg.text.as_bytes());
    hasher.update(b"\0");
    hasher.update(occurrence.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(23);
    hex.push_str("import-");
    for byte in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn sender_slug(name: &str) -> String {
    let mut out = String::from("import:");
    for ch in name.trim().chars().take(48) {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() {
            out.push('_');
        }
    }
    out
}

impl Archive {
    /// Merges parsed `.txt` messages into an existing non-locked chat inside
    /// a single savepoint batch, skipping exact re-imports and near-matching
    /// messages already synced from WhatsApp.
    pub(crate) fn import_chat_txt(
        &self,
        chat: &str,
        own_jid: &str,
        parsed: &ParsedChat,
        my_name: &str,
        include_system: bool,
    ) -> Result<ImportCounts> {
        let known = self
            .chat(chat)?
            .context("This chat is no longer available")?;
        ensure!(!known.locked, "Locked chats cannot be imported into");

        let my_trimmed = my_name.trim();
        let batch = Batch::begin(&self.connection)?;
        let mut counts = ImportCounts {
            unrecognized: parsed.unrecognized_lines as u64,
            ..ImportCounts::default()
        };
        let mut seen_occurrences: HashMap<(i64, Option<&str>, &str), u32> = HashMap::new();

        for (idx, msg) in parsed.messages.iter().enumerate() {
            if msg.sender.is_none() && !include_system {
                counts.system_skipped += 1;
                continue;
            }
            let from_me = msg.sender.as_deref().is_some_and(|s| {
                !my_trimmed.is_empty() && s.trim().eq_ignore_ascii_case(my_trimmed)
            });

            let occ_key = (msg.timestamp, msg.sender.as_deref(), msg.text.as_str());
            let occurrence = *seen_occurrences
                .entry(occ_key)
                .and_modify(|n| *n += 1)
                .or_insert(0);
            let id = deterministic_id(chat, msg, occurrence);

            let id_exists: bool = batch
                .query_row(
                    "SELECT 1 FROM messages WHERE chat = ?1 AND id = ?2 LIMIT 1",
                    params![chat, id],
                    |_| Ok(()),
                )
                .is_ok();
            if id_exists || self.message_removed(chat, &id)? {
                counts.skipped += 1;
                continue;
            }

            // Skip if an already-synced WhatsApp message has matching direction,
            // exact text, and timestamp within ±60 seconds (minute precision in .txt).
            let near_duplicate: bool = batch
                .query_row(
                    "SELECT 1 FROM messages
                     WHERE chat = ?1 AND from_me = ?2
                       AND ABS(timestamp - ?3) <= 60
                       AND json_extract(content, '$.text') = ?4
                     LIMIT 1",
                    params![chat, from_me, msg.timestamp, msg.text],
                    |_| Ok(()),
                )
                .is_ok();
            if near_duplicate {
                counts.skipped += 1;
                continue;
            }

            let sender = if from_me {
                own_jid.to_owned()
            } else {
                match &msg.sender {
                    Some(name) => sender_slug(name),
                    None => "import:system".to_owned(),
                }
            };

            let message = Message {
                id,
                chat: chat.to_owned(),
                sender,
                sender_name: msg.sender.clone(),
                from_me,
                timestamp: msg.timestamp,
                history_order: Some(idx as i64),
                content: Content::Text {
                    text: msg.text.clone(),
                    preview: None,
                },
                status: if from_me {
                    Delivery::Read
                } else {
                    Delivery::None
                },
                delivered_at: None,
                read_at: None,
                quoted: None,
                reactions: Vec::new(),
                edited: false,
                mentions: Vec::new(),
                forwarded: false,
                thumbnail: None,
            };
            self.insert_message(&message, None)?;
            counts.imported += 1;
        }

        batch.commit()?;
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Chat;

    fn test_archive() -> Archive {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.db");
        let archive = Archive::open(&path).unwrap();
        std::mem::forget(dir);
        archive
    }

    #[test]
    fn parses_waclone_format_with_unicode_space_and_multiline() {
        let sample = "\u{FEFF}12/18/25, 11:16\u{202F}AM - almira: jam\n\
                      12/18/25, 11:16\u{202F}AM - almira: dmna? https://example.com/a:b\n\
                      baris kedua\n\
                      12/18/25, 11:22\u{202F}AM - zim: <Media omitted>\n\
                      12/18/25, 11:25\u{202F}AM - Messages and calls are end-to-end encrypted.\n";

        let parsed = parse_whatsapp_txt(sample);
        assert_eq!(parsed.messages.len(), 4);
        assert_eq!(parsed.media_messages, 1);
        assert_eq!(parsed.system_messages, 1);
        assert_eq!(parsed.unrecognized_lines, 0);
        assert_eq!(parsed.messages[0].sender.as_deref(), Some("almira"));
        assert_eq!(parsed.messages[0].text, "jam");
        assert_eq!(
            parsed.messages[1].text,
            "dmna? https://example.com/a:b\nbaris kedua"
        );
        assert!(parsed.messages[2].is_media);
        assert_eq!(parsed.messages[3].sender, None);
        assert_eq!(parsed.senders[0], ("almira".to_owned(), 2));
        assert_eq!(parsed.senders[1], ("zim".to_owned(), 1));
    }

    #[test]
    fn parses_day_month_and_24h_zapfast_export() {
        let sample = "28/12/2026, 09:30:15 - Budi: Halo semua\n\
                      28/12/2026, 09:31:00 - You: <Media tidak disertakan>\n";
        let parsed = parse_whatsapp_txt(sample);
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.media_messages, 1);
        assert!(parsed.messages[1].is_media);
        assert_eq!(parsed.messages[0].sender.as_deref(), Some("Budi"));
    }

    #[test]
    fn merges_and_deduplicates_idempotently() {
        let archive = test_archive();
        let chat_id = "628123456789@s.whatsapp.net";
        archive
            .upsert_chat(&Chat::new(chat_id.to_owned(), "Almira".to_owned()))
            .unwrap();

        let sample = "12/18/25, 11:16 AM - almira: halo\n\
                      12/18/25, 11:17 AM - zim: hai juga\n\
                      12/18/25, 11:18 AM - Pemberitahuan sistem\n";
        let parsed = parse_whatsapp_txt(sample);

        // Pre-insert an already-synced WhatsApp message within 30s of the first line.
        archive
            .insert_message(
                &Message {
                    id: "WA-EXISTING-1".to_owned(),
                    chat: chat_id.to_owned(),
                    sender: chat_id.to_owned(),
                    sender_name: Some("Almira".to_owned()),
                    from_me: false,
                    timestamp: parsed.messages[0].timestamp + 30,
                    history_order: None,
                    content: Content::Text {
                        text: "halo".to_owned(),
                        preview: None,
                    },
                    status: Delivery::None,
                    delivered_at: None,
                    read_at: None,
                    quoted: None,
                    reactions: Vec::new(),
                    edited: false,
                    mentions: Vec::new(),
                    forwarded: false,
                    thumbnail: None,
                },
                None,
            )
            .unwrap();

        let first = archive
            .import_chat_txt(chat_id, "me@s.whatsapp.net", &parsed, "zim", false)
            .unwrap();
        assert_eq!(first.imported, 1);
        assert_eq!(first.skipped, 1);
        assert_eq!(first.system_skipped, 1);

        // Re-importing the exact same file adds zero duplicates.
        let second = archive
            .import_chat_txt(chat_id, "me@s.whatsapp.net", &parsed, "zim", false)
            .unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.skipped, 2);
        assert_eq!(second.system_skipped, 1);
    }
}
