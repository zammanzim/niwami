//! Local WhatsApp `.txt` and `.zip` export import and merge into an existing chat.
//!
//! Uses only local storage and deterministic SHA-256 IDs so re-importing the
//! same file never duplicates messages, tracks each import in `import_batches`
//! for safe per-batch undo, and never logs message contents.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension as _, params};
use sha2::{Digest, Sha256};

use super::{Archive, Batch};
use crate::model::{Content, Delivery, ImportBatch, Media, MediaState, Message};

/// Maximum export `.txt` file size allowed for local import (64 MiB).
pub const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum size of a single extracted media entry from a `.zip` export (32 MiB).
pub const MAX_ZIP_MEDIA_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum total size for a `.zip` export or extracted media budget (256 MiB).
pub const MAX_ZIP_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
/// Prefix given to in-memory preview message IDs before the user confirms import.
pub const IMPORT_PREVIEW_ID_PREFIX: &str = "import-preview-";
/// Maximum number of preview messages merged in-memory into the live chat view.
pub const MAX_PREVIEW_MESSAGES: usize = 500;

/// One message parsed from a WhatsApp `.txt` export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedMessage {
    pub timestamp: i64,
    /// `None` denotes a WhatsApp system notice line without a `sender: text` prefix.
    pub sender: Option<String>,
    pub text: String,
    pub is_media: bool,
    /// Safe attachment basename extracted from `(file attached)`, `(file terlampir)`,
    /// or `<attached: ...>` when present.
    pub attachment: Option<String>,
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

/// Raw contents and archive index obtained from scanning a `.txt` or `.zip` export.
#[derive(Clone, Debug)]
pub struct ExportScan {
    pub file_name: String,
    pub raw_txt: String,
    pub is_zip: bool,
    /// Lowercase basenames of non-`.txt` entries inside a `.zip` export.
    pub zip_entries: HashSet<String>,
}

/// Summary reported after merging parsed messages into the local archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportCounts {
    pub batch_id: Option<String>,
    pub imported: u64,
    pub media_imported: u64,
    pub skipped: u64,
    pub system_skipped: u64,
    pub unrecognized: u64,
}

/// Summary returned after undoing one confirmed import batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoImportResult {
    pub removed_messages: u64,
    pub media_paths: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug)]
struct RawHeader<'a> {
    p1: u32,
    p2: u32,
    year: i32,
    iso_ymd: bool,
    date_sep: char,
    time_dot: bool,
    has_ampm: bool,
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

fn trim_bidi(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, '\u{FEFF}' | '\u{200E}' | '\u{200F}') || c.is_whitespace())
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

fn take_date_sep(s: &str) -> Option<(char, &str)> {
    let ch = s.chars().next()?;
    if matches!(ch, '/' | '.' | '-') {
        Some((ch, &s[ch.len_utf8()..]))
    } else {
        None
    }
}

fn parse_header_line(raw_line: &str) -> Option<RawHeader<'_>> {
    let line = strip_bidi_and_bom(raw_line);
    let bracketed = line.starts_with('[');
    let rest = if bracketed { &line[1..] } else { line };

    let (first, after_first) = take_digits(rest, 1, 4)?;
    let (date_sep, after_sep1) = take_date_sep(after_first)?;

    let (iso_ymd, p1_str, p2_str, yr_str, rest) = if first.len() == 4 {
        if !matches!(date_sep, '-' | '/') {
            return None;
        }
        let (m, r) = take_digits(after_sep1, 1, 2)?;
        let r = r.strip_prefix(date_sep)?;
        let (d, r) = take_digits(r, 1, 2)?;
        (true, m, d, first, r)
    } else if first.len() <= 2 {
        let (second, r) = take_digits(after_sep1, 1, 2)?;
        let r = r.strip_prefix(date_sep)?;
        let (yr, r) = take_digits(r, 2, 4)?;
        (false, first, second, yr, r)
    } else {
        return None;
    };

    let year = normalize_year(yr_str)?;
    // Comma after date is optional (Indonesian exports often omit it: `30/12/26 09.15 - ...`).
    let rest = rest.strip_prefix(',').unwrap_or(rest);
    if !rest.starts_with(is_ws) {
        return None;
    }
    let rest = rest.trim_start_matches(is_ws);

    let (hr_str, rest) = take_digits(rest, 1, 2)?;
    let time_sep = rest.chars().next()?;
    if !matches!(time_sep, ':' | '.') {
        return None;
    }
    let time_dot = time_sep == '.';
    let rest = &rest[time_sep.len_utf8()..];
    let (min_str, rest) = take_digits(rest, 2, 2)?;
    let (sec_str, rest) = if let Some(after_sec) = rest.strip_prefix(time_sep) {
        let (sec, tail) = take_digits(after_sec, 2, 2)?;
        (Some(sec), tail)
    } else {
        (None, rest)
    };

    let rest_ws = rest.trim_start_matches(is_ws);
    let (ampm, rest) = parse_ampm(rest_ws);
    let has_ampm = ampm.is_some();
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

    let p1: u32 = p1_str.parse().ok()?;
    let p2: u32 = p2_str.parse().ok()?;
    let mut hour: i32 = hr_str.parse().ok()?;
    let minute: i32 = min_str.parse().ok()?;
    let second: i32 = sec_str.and_then(|s| s.parse().ok()).unwrap_or(0);

    if !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return None;
    }
    match ampm {
        Some(true) => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            if hour == 12 {
                hour = 0;
            }
        }
        Some(false) => {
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
        iso_ymd,
        date_sep,
        time_dot,
        has_ampm,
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
    let non_iso: Vec<&RawHeader<'_>> = headers.iter().filter(|h| !h.iso_ymd).collect();
    if non_iso
        .iter()
        .any(|h| h.p1 > 12 && (1..=12).contains(&h.p2))
    {
        return DateOrder::DayMonth;
    }
    if non_iso
        .iter()
        .any(|h| h.p2 > 12 && (1..=12).contains(&h.p1))
    {
        return DateOrder::MonthDay;
    }
    if non_iso.iter().any(|h| h.time_dot || h.date_sep == '.') {
        return DateOrder::DayMonth;
    }
    if non_iso.iter().any(|h| h.has_ampm) {
        return DateOrder::MonthDay;
    }
    DateOrder::DayMonth
}

fn header_timestamp(h: RawHeader<'_>, order: DateOrder, tz: &jiff::tz::TimeZone) -> Option<i64> {
    let (month, day) = if h.iso_ymd {
        (h.p1, h.p2)
    } else {
        match order {
            DateOrder::MonthDay => (h.p1, h.p2),
            DateOrder::DayMonth => (h.p2, h.p1),
        }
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

fn safe_basename(raw: &str) -> Option<String> {
    let name = raw
        .rsplit(['/', '\\'])
        .next()
        .map(trim_bidi)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")?;
    Some(name.to_owned())
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    if s.len() < suffix.len() {
        return None;
    }
    let split = s.len() - suffix.len();
    if !s.is_char_boundary(split) {
        return None;
    }
    s[split..].eq_ignore_ascii_case(suffix).then_some(&s[..split])
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() || !s.is_char_boundary(prefix.len()) {
        return None;
    }
    s[..prefix.len()]
        .eq_ignore_ascii_case(prefix)
        .then_some(&s[prefix.len()..])
}

/// Extracts `(attachment_basename, optional_caption)` from an Android or iOS
/// WhatsApp attachment line.
pub(crate) fn extract_attachment_and_caption(text: &str) -> (Option<String>, Option<String>) {
    let (first_line, rest) = match text.split_once('\n') {
        Some((a, b)) => (a, Some(b)),
        None => (text, None),
    };
    let line = trim_bidi(first_line);
    let caption = rest
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    for suffix in ["(file attached)", "(file terlampir)"] {
        if let Some(before) = strip_suffix_ci(line, suffix)
            && let Some(name) = safe_basename(before.trim())
        {
            return (Some(name), caption);
        }
    }
    if let Some(after_prefix) = strip_prefix_ci(line, "<attached:")
        && let Some(inner) = after_prefix.strip_suffix('>')
        && let Some(name) = safe_basename(inner.trim())
    {
        return (Some(name), caption);
    }
    (None, None)
}

fn is_media_omitted(text: &str) -> bool {
    let trimmed = trim_bidi(text).to_ascii_lowercase();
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
            | "gambar tidak disertakan"
            | "video tidak disertakan"
            | "audio tidak disertakan"
            | "stiker tidak disertakan"
            | "dokumen tidak disertakan"
            | "gif tidak disertakan"
    ) || trimmed.ends_with("(file attached)")
        || trimmed.ends_with("(file terlampir)")
        || (trimmed.starts_with("<attached:") && trimmed.ends_with('>'))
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
            if let Some(ref s) = sender {
                *sender_counts.entry(s.clone()).or_insert(0) += 1;
            } else {
                result.system_messages += 1;
            }
            result.messages.push(ParsedMessage {
                timestamp,
                sender,
                text,
                is_media: false,
                attachment: None,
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

    // Trim trailing blank lines and classify media/attachments after continuations join.
    for msg in &mut result.messages {
        while msg.text.ends_with('\n') {
            msg.text.pop();
        }
        if msg.sender.is_some() {
            let (attachment, _) = extract_attachment_and_caption(&msg.text);
            msg.is_media = attachment.is_some() || is_media_omitted(&msg.text);
            msg.attachment = attachment;
            if msg.is_media {
                result.media_messages += 1;
            }
        }
    }

    let mut senders: Vec<(String, usize)> = sender_counts.into_iter().collect();
    senders.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    result.senders = senders;
    result
}

/// Scans a local WhatsApp `.txt` or `.zip` export without extracting media yet.
pub fn scan_export_file(path: &Path) -> Result<ExportScan, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read file: {e}"))?;
    if !meta.is_file() {
        return Err("Selected path is not a regular file".to_owned());
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("chat.txt")
        .to_owned();
    let is_zip = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));

    if !is_zip {
        if meta.len() > MAX_IMPORT_BYTES {
            return Err("File is too large (max 64 MiB)".to_owned());
        }
        let bytes = std::fs::read(path).map_err(|e| format!("Could not read file: {e}"))?;
        let raw_txt = String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        return Ok(ExportScan {
            file_name,
            raw_txt,
            is_zip: false,
            zip_entries: HashSet::new(),
        });
    }

    if meta.len() > MAX_ZIP_TOTAL_BYTES {
        return Err("Archive is too large (max 256 MiB)".to_owned());
    }
    let file = std::fs::File::open(path).map_err(|e| format!("Could not open archive: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("This file is not a valid zip: {e}"))?;

    let mut chosen_txt: Option<usize> = None;
    let mut chosen_is_chat_txt = false;
    let mut zip_entries = HashSet::new();

    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            continue;
        };
        if name.contains("__MACOSX/") {
            continue;
        }
        let Some(base) = safe_basename(&name) else {
            continue;
        };
        if base.starts_with('.') {
            continue;
        }
        let lower = base.to_ascii_lowercase();
        if lower.ends_with(".txt") {
            let is_chat = lower == "_chat.txt";
            if is_chat || (!chosen_is_chat_txt && chosen_txt.is_none()) {
                chosen_txt = Some(index);
                chosen_is_chat_txt = is_chat;
            }
        } else {
            zip_entries.insert(lower);
        }
    }

    let txt_index = chosen_txt
        .ok_or_else(|| "No WhatsApp .txt chat file found inside this .zip archive".to_owned())?;
    let mut entry = archive
        .by_index(txt_index)
        .map_err(|e| format!("Could not read chat file from archive: {e}"))?;
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Could not read chat file from archive: {e}"))?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err("Chat text inside archive is too large (max 64 MiB)".to_owned());
    }
    let raw_txt = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());

    Ok(ExportScan {
        file_name,
        raw_txt,
        is_zip: true,
        zip_entries,
    })
}

/// Builds bounded in-memory preview `Message` rows for live display inside the
/// open conversation before the user confirms writing to SQLite.
pub fn build_preview_messages(
    chat: &str,
    own_jid: &str,
    messages: &[ParsedMessage],
    my_name: &str,
    include_system: bool,
    zip_entries: &HashSet<String>,
) -> (Vec<Message>, bool) {
    let my_trimmed = my_name.trim();
    let filtered: Vec<&ParsedMessage> = messages
        .iter()
        .filter(|m| include_system || m.sender.is_some())
        .collect();
    let truncated = filtered.len() > MAX_PREVIEW_MESSAGES;
    let start = filtered.len().saturating_sub(MAX_PREVIEW_MESSAGES);

    let out = filtered[start..]
        .iter()
        .enumerate()
        .map(|(idx, msg)| {
            let from_me = msg.sender.as_deref().is_some_and(|s| {
                !my_trimmed.is_empty() && s.trim().eq_ignore_ascii_case(my_trimmed)
            });
            let sender = if from_me {
                own_jid.to_owned()
            } else {
                match &msg.sender {
                    Some(name) => sender_slug(name),
                    None => "import:system".to_owned(),
                }
            };
            let display_text = if let Some(att) = &msg.attachment
                && zip_entries.contains(&att.to_ascii_lowercase())
            {
                let (_, caption) = extract_attachment_and_caption(&msg.text);
                match caption {
                    Some(cap) => format!("📎 {att}\n{cap}"),
                    None => format!("📎 {att}"),
                }
            } else {
                msg.text.clone()
            };
            Message {
                id: format!("{IMPORT_PREVIEW_ID_PREFIX}{idx}"),
                chat: chat.to_owned(),
                sender,
                sender_name: msg.sender.clone(),
                from_me,
                timestamp: msg.timestamp,
                history_order: Some((start + idx) as i64),
                content: Content::Text {
                    text: display_text,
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
            }
        })
        .collect();
    (out, truncated)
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

fn make_batch_id(chat: &str, file_name: &str, now: i64, message_count: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(chat.as_bytes());
    hasher.update(b"\0");
    hasher.update(file_name.as_bytes());
    hasher.update(b"\0");
    hasher.update(now.to_le_bytes());
    hasher.update(b"\0");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    hasher.update(nanos.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(message_count.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = format!("imp-{now}-");
    for byte in &digest[..4] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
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

fn sanitize_media_filename(idx: usize, name: &str) -> String {
    let mut clean = String::new();
    for ch in name.chars().take(80) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            clean.push(ch);
        } else {
            clean.push('_');
        }
    }
    if clean.is_empty() {
        format!("{idx}_attachment")
    } else {
        format!("{idx}_{clean}")
    }
}

fn guess_mime(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "3gp" => "video/3gpp",
        "opus" | "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn content_from_extracted_media(
    att_name: &str,
    caption: Option<String>,
    dest_path: PathBuf,
    size: u64,
) -> Content {
    let ext = Path::new(att_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let media = Media {
        mime: guess_mime(&ext).to_owned(),
        size,
        width: None,
        height: None,
        album: None,
        path: Some(dest_path),
        state: MediaState::Idle,
    };
    let upper = att_name.to_ascii_uppercase();
    if ext == "webp" && upper.starts_with("STK-") {
        Content::Sticker {
            media,
            animated: false,
            audio: None,
        }
    } else if matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif"
    ) {
        Content::Image {
            caption,
            media,
            motion: None,
        }
    } else if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "3gp") {
        Content::Video {
            caption,
            media,
            seconds: None,
            gif: false,
            note: false,
        }
    } else if matches!(ext.as_str(), "opus" | "ogg" | "m4a" | "mp3" | "aac" | "wav") {
        Content::Audio {
            media,
            seconds: None,
            voice_note: ext == "opus" || upper.starts_with("PTT-"),
            waveform: Vec::new(),
        }
    } else {
        Content::Document {
            media,
            file_name: att_name.to_owned(),
            caption,
            pages: None,
        }
    }
}

impl Archive {
    /// Estimates how many parsed messages would be skipped as exact or ±60s
    /// near-duplicates against existing rows in `chat` without writing anything.
    pub(crate) fn estimate_import_duplicates(
        &self,
        chat: &str,
        parsed: &ParsedChat,
        my_name: &str,
        include_system: bool,
    ) -> Result<usize> {
        let my_trimmed = my_name.trim();
        let mut seen_occurrences: HashMap<(i64, Option<&str>, &str), u32> = HashMap::new();
        let mut duplicates = 0usize;

        for msg in &parsed.messages {
            if msg.sender.is_none() && !include_system {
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

            let id_exists: bool = self
                .connection
                .query_row(
                    "SELECT 1 FROM messages WHERE chat = ?1 AND id = ?2 LIMIT 1",
                    params![chat, id],
                    |_| Ok(()),
                )
                .is_ok();
            if id_exists || self.message_removed(chat, &id)? {
                duplicates += 1;
                continue;
            }
            let near_duplicate: bool = self
                .connection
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
                duplicates += 1;
            }
        }
        Ok(duplicates)
    }

    /// Merges parsed `.txt` messages into an existing non-locked chat.
    #[cfg(test)]
    pub(crate) fn import_chat_txt(
        &self,
        chat: &str,
        own_jid: &str,
        parsed: &ParsedChat,
        my_name: &str,
        include_system: bool,
    ) -> Result<ImportCounts> {
        self.import_chat_export(
            chat,
            own_jid,
            None,
            "chat.txt",
            parsed,
            my_name,
            include_system,
            None,
        )
    }

    /// Merges parsed `.txt` or `.zip` messages (extracting referenced media files
    /// into `media_cache_dir/imported/<batch_id>/`) inside a single savepoint batch,
    /// recording the batch in `import_batches` for safe undo.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_chat_export(
        &self,
        chat: &str,
        own_jid: &str,
        source_path: Option<&Path>,
        file_name: &str,
        parsed: &ParsedChat,
        my_name: &str,
        include_system: bool,
        media_cache_dir: Option<&Path>,
    ) -> Result<ImportCounts> {
        let known = self
            .chat(chat)?
            .context("This chat is no longer available")?;
        ensure!(!known.locked, "Locked chats cannot be imported into");

        let now = crate::util::now();
        let batch_id = make_batch_id(chat, file_name, now, parsed.messages.len());
        let my_trimmed = my_name.trim();

        // Open zip archive lazily only if source is a `.zip` and media is referenced.
        let mut zip_state: Option<(
            zip::ZipArchive<std::fs::File>,
            HashMap<String, usize>,
            PathBuf,
            u64,
        )> = None;
        let has_attachments = parsed.messages.iter().any(|m| m.attachment.is_some());
        if has_attachments
            && let (Some(src), Some(cache_dir)) = (source_path, media_cache_dir)
            && src
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
            && let Ok(file) = std::fs::File::open(src)
            && let Ok(mut archive) = zip::ZipArchive::new(file)
        {
            let mut map = HashMap::new();
            for index in 0..archive.len() {
                let Ok(entry) = archive.by_index(index) else {
                    continue;
                };
                if entry.is_dir() {
                    continue;
                }
                let Ok(name) = entry.name().map(|n| n.into_owned()) else {
                    continue;
                };
                if name.contains("__MACOSX/") {
                    continue;
                }
                if let Some(base) = safe_basename(&name) {
                    map.entry(base.to_ascii_lowercase()).or_insert(index);
                }
            }
            if !map.is_empty() {
                zip_state = Some((
                    archive,
                    map,
                    cache_dir.join("imported").join(&batch_id),
                    MAX_ZIP_TOTAL_BYTES,
                ));
            }
        }

        let mut created_media_dir: Option<PathBuf> = None;
        let batch = Batch::begin(&self.connection)?;
        let res = (|| -> Result<ImportCounts> {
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

                let mut content = Content::Text {
                    text: msg.text.clone(),
                    preview: None,
                };
                if let (Some(att_name), Some((archive, map, dir, budget))) =
                    (&msg.attachment, &mut zip_state)
                    && let Some(&entry_idx) = map.get(&att_name.to_ascii_lowercase())
                    && *budget > 0
                    && let Ok(mut entry) = archive.by_index(entry_idx)
                {
                    let limit = MAX_ZIP_MEDIA_ENTRY_BYTES.min(*budget);
                    let mut bytes = Vec::new();
                    if entry.by_ref().take(limit + 1).read_to_end(&mut bytes).is_ok()
                        && bytes.len() as u64 <= limit
                    {
                        *budget = budget.saturating_sub(bytes.len() as u64);
                        if std::fs::create_dir_all(&*dir).is_ok() {
                            created_media_dir = Some(dir.clone());
                            let dest = dir.join(sanitize_media_filename(idx, att_name));
                            if std::fs::write(&dest, &bytes).is_ok() {
                                let (_, caption) = extract_attachment_and_caption(&msg.text);
                                content = content_from_extracted_media(
                                    att_name,
                                    caption,
                                    dest,
                                    bytes.len() as u64,
                                );
                                counts.media_imported += 1;
                            }
                        }
                    }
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
                    id: id.clone(),
                    chat: chat.to_owned(),
                    sender,
                    sender_name: msg.sender.clone(),
                    from_me,
                    timestamp: msg.timestamp,
                    history_order: Some(idx as i64),
                    content,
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
                batch.execute(
                    "UPDATE messages SET import_batch = ?3 WHERE chat = ?1 AND id = ?2",
                    params![chat, id, batch_id],
                )?;
                counts.imported += 1;
            }

            if counts.imported > 0 {
                batch.execute(
                    "INSERT INTO import_batches (id, chat, file_name, created_at, message_count, prev_last_activity)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        batch_id,
                        chat,
                        file_name,
                        now,
                        counts.imported as i64,
                        known.last_activity
                    ],
                )?;
                counts.batch_id = Some(batch_id.clone());
            }

            batch.commit()?;
            Ok(counts)
        })();

        if res.is_err()
            && let Some(dir) = created_media_dir
        {
            let _ = std::fs::remove_dir_all(dir);
        }
        res
    }

    /// Returns the most recent confirmed import batch for `chat`, if any.
    pub fn latest_import_batch(&self, chat: &str) -> Result<Option<ImportBatch>> {
        self.connection
            .query_row(
                "SELECT id, chat, file_name, created_at, message_count
                 FROM import_batches
                 WHERE chat = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT 1",
                params![chat],
                |row| {
                    Ok(ImportBatch {
                        id: row.get(0)?,
                        chat: row.get(1)?,
                        file_name: row.get(2)?,
                        created_at: row.get(3)?,
                        message_count: row.get::<_, i64>(4)?.max(0) as u64,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Deletes ONLY the messages belonging to `batch_id` inside `chat`, leaving
    /// all real WhatsApp messages and other import batches completely untouched.
    pub fn undo_import_batch(&self, chat: &str, batch_id: &str) -> Result<UndoImportResult> {
        let batch = Batch::begin(&self.connection)?;
        let prev_last_activity: Option<i64> = batch
            .query_row(
                "SELECT prev_last_activity FROM import_batches WHERE id = ?1 AND chat = ?2",
                params![batch_id, chat],
                |row| row.get(0),
            )
            .optional()?;
        let Some(prev_last_activity) = prev_last_activity else {
            return Ok(UndoImportResult::default());
        };

        let mut media_paths =
            self.cached_media("m.chat = ?1 AND m.import_batch = ?2", params![chat, batch_id])?;

        batch.execute(
            "DELETE FROM stars WHERE chat = ?1 AND id IN
             (SELECT id FROM messages WHERE chat = ?1 AND import_batch = ?2)",
            params![chat, batch_id],
        )?;
        batch.execute(
            "DELETE FROM message_pins WHERE chat = ?1 AND id IN
             (SELECT id FROM messages WHERE chat = ?1 AND import_batch = ?2)",
            params![chat, batch_id],
        )?;
        let removed_messages = batch.execute(
            "DELETE FROM messages WHERE chat = ?1 AND import_batch = ?2",
            params![chat, batch_id],
        )? as u64;
        self.drop_referenced_media(&mut media_paths)?;
        batch.execute(
            "DELETE FROM import_batches WHERE id = ?1 AND chat = ?2",
            params![batch_id, chat],
        )?;
        batch.execute(
            "UPDATE chats
             SET last_activity = MAX(
                 COALESCE((SELECT MAX(timestamp) FROM messages WHERE chat = ?1), 0),
                 ?2
             )
             WHERE id = ?1",
            params![chat, prev_last_activity],
        )?;
        batch.commit()?;
        Ok(UndoImportResult {
            removed_messages,
            media_paths,
        })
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
    fn parses_day_month_and_24h_niwami_export() {
        let sample = "28/12/2026, 09:30:15 - Budi: Halo semua\n\
                      28/12/2026, 09:31:00 - You: <Media tidak disertakan>\n";
        let parsed = parse_whatsapp_txt(sample);
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.media_messages, 1);
        assert!(parsed.messages[1].is_media);
        assert_eq!(parsed.messages[0].sender.as_deref(), Some("Budi"));
    }

    #[test]
    fn parses_indonesian_dot_time_and_no_comma() {
        let sample = "30/12/26 09.15 - Budi: Halo\n\
                      30/12/26 09.16 - Saya: IMG-001.jpg (file terlampir)\n\
                      Caption foto\n";
        let parsed = parse_whatsapp_txt(sample);
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.unrecognized_lines, 0);
        assert_eq!(parsed.media_messages, 1);
        assert_eq!(parsed.messages[0].sender.as_deref(), Some("Budi"));
        assert_eq!(parsed.messages[0].text, "Halo");
        assert_eq!(parsed.messages[1].sender.as_deref(), Some("Saya"));
        assert_eq!(parsed.messages[1].attachment.as_deref(), Some("IMG-001.jpg"));
        assert!(parsed.messages[1].is_media);
    }

    #[test]
    fn parses_ios_bracket_and_iso_dates() {
        let sample = "[2026-12-30, 09:15:30] Alice: <attached: photo.jpg>\n\
                      [2026-12-30, 09:16:00] Bob: Nice shot!\n";
        let parsed = parse_whatsapp_txt(sample);
        assert_eq!(parsed.messages.len(), 2);
        assert_eq!(parsed.media_messages, 1);
        assert_eq!(parsed.messages[0].attachment.as_deref(), Some("photo.jpg"));
        assert_eq!(parsed.messages[1].text, "Nice shot!");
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
        assert!(first.batch_id.is_some());

        // Re-importing the exact same file adds zero duplicates.
        let second = archive
            .import_chat_txt(chat_id, "me@s.whatsapp.net", &parsed, "zim", false)
            .unwrap();
        assert_eq!(second.imported, 0);
        assert_eq!(second.skipped, 2);
        assert_eq!(second.system_skipped, 1);
        assert!(second.batch_id.is_none());
    }

    #[test]
    fn undo_import_batch_removes_only_imported_and_keeps_real_messages() {
        let archive = test_archive();
        let chat_id = "628123456789@s.whatsapp.net";
        archive
            .upsert_chat(&Chat::new(chat_id.to_owned(), "Budi".to_owned()))
            .unwrap();

        let real_ts = 1_700_000_000;
        archive
            .insert_message(
                &Message {
                    id: "WA-REAL-1".to_owned(),
                    chat: chat_id.to_owned(),
                    sender: chat_id.to_owned(),
                    sender_name: Some("Budi".to_owned()),
                    from_me: false,
                    timestamp: real_ts,
                    history_order: None,
                    content: Content::Text {
                        text: "Pesan asli WA".to_owned(),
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

        let sample = "30/12/26 09.15 - Budi: Pesan import 1\n\
                      30/12/26 09.16 - Saya: Pesan import 2\n";
        let parsed = parse_whatsapp_txt(sample);
        let imported = archive
            .import_chat_txt(chat_id, "me@s.whatsapp.net", &parsed, "Saya", false)
            .unwrap();
        assert_eq!(imported.imported, 2);
        let batch_id = imported.batch_id.expect("batch id");

        assert!(archive.latest_import_batch(chat_id).unwrap().is_some());

        let undone = archive.undo_import_batch(chat_id, &batch_id).unwrap();
        assert_eq!(undone.removed_messages, 2);
        assert!(archive.latest_import_batch(chat_id).unwrap().is_none());

        let remaining = archive.messages(chat_id, None, 20).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "WA-REAL-1");
        assert_eq!(archive.chat(chat_id).unwrap().unwrap().last_activity, real_ts);

        // User can re-import again cleanly after undoing.
        let reimported = archive
            .import_chat_txt(chat_id, "me@s.whatsapp.net", &parsed, "Saya", false)
            .unwrap();
        assert_eq!(reimported.imported, 2);
    }
}
