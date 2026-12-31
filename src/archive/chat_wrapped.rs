//! Local per-chat activity statistics ("Chat Wrapped") computed directly from `archive.db`.
//!
//! Zero network requests, zero telemetry, and no raw message text leaves this module.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use rusqlite::params;

use super::Archive;
use crate::model::{ChatWrapped, Content, Reaction, WrappedDay, WrappedSender};

/// Maximum number of emoji chips returned on the Media & Emojis slide.
const MAX_TOP_EMOJIS: usize = 6;
/// Maximum number of senders returned in the leaderboard.
const MAX_TOP_SENDERS: usize = 5;

#[derive(Default)]
struct SenderAccum {
    sender: String,
    name: Option<String>,
    from_me: bool,
    count: u32,
}

impl Archive {
    /// Computes local wrapped statistics for `chat` using the system time zone.
    /// When `year` is `None`, every locally stored message is included; otherwise
    /// only messages from that local calendar year are counted, while
    /// `available_years` always lists every year present in the chat.
    pub fn chat_wrapped(&self, chat: &str, year: Option<i32>) -> Result<ChatWrapped> {
        let zone = TimeZone::system();
        self.chat_wrapped_in(chat, year, &zone)
    }

    pub(crate) fn chat_wrapped_in(
        &self,
        chat: &str,
        year: Option<i32>,
        zone: &TimeZone,
    ) -> Result<ChatWrapped> {
        let mut stats = ChatWrapped {
            chat: chat.to_owned(),
            year,
            ..ChatWrapped::default()
        };

        let mut stmt = self.connection.prepare(
            "SELECT sender, sender_name, from_me, timestamp, content, reactions
             FROM messages
             WHERE chat = ?1
             ORDER BY timestamp ASC",
        )?;

        let mut years = std::collections::BTreeSet::new();
        let mut day_counts: BTreeMap<(i32, i8, i8), (Date, u32)> = BTreeMap::new();
        let mut emojis: HashMap<String, (String, u32)> = HashMap::new();
        let mut senders: HashMap<String, SenderAccum> = HashMap::new();

        let rows = stmt.query_map(params![chat], |row| {
            let sender: String = row.get(0)?;
            let sender_name: Option<String> = row.get(1)?;
            let from_me: bool = row.get::<_, i64>(2)? != 0;
            let timestamp: i64 = row.get(3)?;
            let content_json: String = row.get(4)?;
            let reactions_json: String = row.get(5)?;
            Ok((
                sender,
                sender_name,
                from_me,
                timestamp,
                content_json,
                reactions_json,
            ))
        })?;

        for row in rows {
            let (sender, sender_name, from_me, timestamp, content_json, reactions_json) = row?;
            let Ok(content) = serde_json::from_str::<Content>(&content_json) else {
                continue;
            };
            // Deleted tombstones and timer-change system rows are not real messages.
            if matches!(
                content,
                Content::Revoked | Content::DisappearingTimer { .. }
            ) {
                continue;
            }
            let Some(when) = Timestamp::from_second(timestamp)
                .ok()
                .map(|t| t.to_zoned_datetime(zone.clone()))
            else {
                continue;
            };

            let msg_year = i32::from(when.year());
            years.insert(msg_year);

            if let Some(target_year) = year
                && msg_year != target_year
            {
                continue;
            }

            if matches!(content, Content::Call { .. }) {
                stats.media_calls = stats.media_calls.saturating_add(1);
                continue;
            }

            stats.total_messages = stats.total_messages.saturating_add(1);
            if from_me {
                stats.sent_by_me = stats.sent_by_me.saturating_add(1);
            } else {
                stats.received = stats.received.saturating_add(1);
            }

            stats.first_ts = Some(stats.first_ts.map_or(timestamp, |t| t.min(timestamp)));
            stats.last_ts = Some(stats.last_ts.map_or(timestamp, |t| t.max(timestamp)));

            let hour = when.hour();
            if (0..24).contains(&hour) {
                stats.hourly_counts[hour as usize] =
                    stats.hourly_counts[hour as usize].saturating_add(1);
                if !(5..22).contains(&hour) {
                    stats.night_owl_messages = stats.night_owl_messages.saturating_add(1);
                }
            }

            let date = when.date();
            let weekday_idx = match date.weekday() {
                Weekday::Monday => 0,
                Weekday::Tuesday => 1,
                Weekday::Wednesday => 2,
                Weekday::Thursday => 3,
                Weekday::Friday => 4,
                Weekday::Saturday => 5,
                Weekday::Sunday => 6,
            };
            stats.weekday_counts[weekday_idx] =
                stats.weekday_counts[weekday_idx].saturating_add(1);

            let month_idx = (when.month().saturating_sub(1) as usize).min(11);
            stats.monthly_counts[month_idx] = stats.monthly_counts[month_idx].saturating_add(1);

            let day_key = (i32::from(date.year()), date.month(), date.day());
            let entry = day_counts.entry(day_key).or_insert((date, 0));
            entry.1 = entry.1.saturating_add(1);

            let sender_key = if from_me {
                "__me__".to_owned()
            } else {
                sender.clone()
            };
            let clean_name = sender_name
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let sender_entry = senders.entry(sender_key).or_insert_with(|| SenderAccum {
                sender: sender.clone(),
                name: clean_name.clone(),
                from_me,
                count: 0,
            });
            if clean_name.is_some() {
                sender_entry.name = clean_name;
            }
            sender_entry.count = sender_entry.count.saturating_add(1);

            let mut text_words = 0u32;
            match &content {
                Content::Text { text, .. } | Content::Interactive { text, .. } => {
                    text_words = count_words(text);
                    count_emojis(text, &mut emojis);
                }
                Content::Image { caption, .. } => {
                    stats.media_photos = stats.media_photos.saturating_add(1);
                    if let Some(caption) = caption {
                        text_words = count_words(caption);
                        count_emojis(caption, &mut emojis);
                    }
                }
                Content::Video { caption, .. } => {
                    stats.media_videos = stats.media_videos.saturating_add(1);
                    if let Some(caption) = caption {
                        text_words = count_words(caption);
                        count_emojis(caption, &mut emojis);
                    }
                }
                Content::Sticker { .. } => {
                    stats.media_stickers = stats.media_stickers.saturating_add(1);
                }
                Content::StickerPack { caption, .. } => {
                    if let Some(caption) = caption {
                        text_words = count_words(caption);
                        count_emojis(caption, &mut emojis);
                    }
                }
                Content::Audio { .. } => {
                    stats.media_audio = stats.media_audio.saturating_add(1);
                }
                Content::Document { caption, .. } => {
                    stats.media_docs = stats.media_docs.saturating_add(1);
                    if let Some(caption) = caption {
                        text_words = count_words(caption);
                        count_emojis(caption, &mut emojis);
                    }
                }
                _ => {}
            }

            if text_words > 0 {
                stats.total_words = stats.total_words.saturating_add(text_words);
                if from_me {
                    stats.sent_words = stats.sent_words.saturating_add(text_words);
                } else {
                    stats.received_words = stats.received_words.saturating_add(text_words);
                }
            }

            if !reactions_json.is_empty()
                && reactions_json != "[]"
                && let Ok(reactions) = serde_json::from_str::<Vec<Reaction>>(&reactions_json)
            {
                for reaction in reactions {
                    stats.total_reactions = stats.total_reactions.saturating_add(1);
                    count_emojis(&reaction.emoji, &mut emojis);
                }
            }
        }

        stats.available_years = years.into_iter().rev().collect();
        stats.active_days = day_counts.len() as u32;

        // Compute busiest day and longest consecutive-day streak in one sorted pass.
        let mut best_day: Option<WrappedDay> = None;
        let mut best_streak = 0u32;
        let mut best_start: Option<Date> = None;
        let mut best_end: Option<Date> = None;
        let mut cur_streak = 0u32;
        let mut cur_start: Option<Date> = None;
        let mut prev_date: Option<Date> = None;

        for ((y, m, d), (date, count)) in day_counts {
            if best_day.as_ref().is_none_or(|best| count >= best.count) {
                best_day = Some(WrappedDay {
                    year: y,
                    month: m,
                    day: d,
                    count,
                });
            }

            let contiguous =
                prev_date.is_some_and(|prev| date.since(prev).is_ok_and(|s| s.get_days() == 1));
            if contiguous {
                cur_streak = cur_streak.saturating_add(1);
            } else {
                cur_streak = 1;
                cur_start = Some(date);
            }
            if cur_streak > best_streak {
                best_streak = cur_streak;
                best_start = cur_start;
                best_end = Some(date);
            }
            prev_date = Some(date);
        }

        stats.busiest_day = best_day;
        stats.longest_streak = best_streak;
        stats.streak_start = best_start.map(|d| (i32::from(d.year()), d.month(), d.day()));
        stats.streak_end = best_end.map(|d| (i32::from(d.year()), d.month(), d.day()));

        let mut top_emojis: Vec<(String, u32)> = emojis.into_values().collect();
        top_emojis.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_emojis.truncate(MAX_TOP_EMOJIS);
        stats.top_emojis = top_emojis;

        let mut top_senders: Vec<WrappedSender> = senders
            .into_values()
            .map(|entry| WrappedSender {
                sender: entry.sender,
                name: entry.name,
                from_me: entry.from_me,
                count: entry.count,
            })
            .collect();
        top_senders.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.sender.cmp(&b.sender)));
        top_senders.truncate(MAX_TOP_SENDERS);
        stats.top_senders = top_senders;

        Ok(stats)
    }
}

fn count_words(text: &str) -> u32 {
    text.split_whitespace().count() as u32
}

fn is_regional_indicator(ch: char) -> bool {
    matches!(ch, '\u{1f1e6}'..='\u{1f1ff}')
}

fn is_skin_tone(ch: char) -> bool {
    matches!(ch, '\u{1f3fb}'..='\u{1f3ff}')
}

fn is_variation_selector(ch: char) -> bool {
    matches!(ch, '\u{fe0e}' | '\u{fe0f}')
}

fn is_emoji_starter(ch: char) -> bool {
    matches!(
        ch,
        '\u{1f300}'..='\u{1faff}'
            | '\u{2600}'..='\u{27bf}'
            | '\u{2b50}'
            | '\u{2b55}'
            | '\u{231a}'
            | '\u{231b}'
            | '\u{23f0}'
            | '\u{23f3}'
    )
}

/// Counts emoji clusters without pulling in an external Unicode segmentation crate.
/// Variation selectors are stripped from the dedup key so `❤` and `❤️` count together.
fn count_emojis(text: &str, out: &mut HashMap<String, (String, u32)>) {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let mut display = String::new();
        let mut key = String::new();

        if is_regional_indicator(ch) {
            if let Some(&next) = chars.peek()
                && is_regional_indicator(next)
            {
                let next = chars.next().unwrap();
                display.push(ch);
                display.push(next);
                key.push(ch);
                key.push(next);
            } else {
                continue;
            }
        } else if is_emoji_starter(ch) {
            display.push(ch);
            key.push(ch);
            loop {
                match chars.peek().copied() {
                    Some(next) if is_variation_selector(next) => {
                        display.push(chars.next().unwrap());
                    }
                    Some(next) if is_skin_tone(next) => {
                        let tone = chars.next().unwrap();
                        display.push(tone);
                        key.push(tone);
                    }
                    Some('\u{200d}') => {
                        let zwj = chars.next().unwrap();
                        display.push(zwj);
                        key.push(zwj);
                        if let Some(joined) = chars.next() {
                            display.push(joined);
                            key.push(joined);
                        } else {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        } else {
            continue;
        }

        if key.is_empty() {
            continue;
        }
        let entry = out.entry(key).or_insert((display, 0));
        entry.1 = entry.1.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CallStatus, Media};

    fn test_archive() -> Archive {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.db");
        let archive = Archive::open(&path).unwrap();
        std::mem::forget(dir);
        archive
    }

    fn insert_msg(
        archive: &Archive,
        chat: &str,
        id: &str,
        sender: &str,
        sender_name: Option<&str>,
        from_me: bool,
        timestamp: i64,
        content: &Content,
        reactions: &[Reaction],
    ) {
        let content_json = serde_json::to_string(content).unwrap();
        let reactions_json = serde_json::to_string(reactions).unwrap();
        archive
            .connection
            .execute(
                "INSERT INTO messages (chat, id, sender, sender_name, from_me, timestamp, content, reactions)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    chat,
                    id,
                    sender,
                    sender_name,
                    i64::from(from_me),
                    timestamp,
                    content_json,
                    reactions_json,
                ],
            )
            .unwrap();
    }

    fn utc_ts(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
        Date::new(year, month, day)
            .unwrap()
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
            + i64::from(hour) * 3600
            + i64::from(minute) * 60
    }

    #[test]
    fn empty_chat_returns_zeroed_stats() {
        let archive = test_archive();
        let wrapped = archive
            .chat_wrapped_in("123@s.whatsapp.net", None, &TimeZone::UTC)
            .unwrap();
        assert_eq!(wrapped.total_messages, 0);
        assert_eq!(wrapped.longest_streak, 0);
        assert!(wrapped.available_years.is_empty());
        assert!(wrapped.top_emojis.is_empty());
        assert!(wrapped.top_senders.is_empty());
    }

    #[test]
    fn computes_streaks_media_emojis_years_and_senders() {
        let archive = test_archive();
        let chat = "group@g.us";
        let text = |s: &str| Content::Text {
            text: s.into(),
            preview: None,
        };
        let dummy_media = || Media {
            mime: "application/octet-stream".into(),
            size: 0,
            width: None,
            height: None,
            album: None,
            path: None,
            state: crate::model::MediaState::Idle,
        };

        // 2025 message (outside 2026 filter, but listed in available_years)
        insert_msg(
            &archive,
            chat,
            "m0",
            "alice@s.whatsapp.net",
            Some("Alice"),
            false,
            utc_ts(2025, 12, 31, 23, 30),
            &text("Happy new year ❤"),
            &[],
        );
        // 2026 3-day streak: Jan 1, Jan 2, Jan 3
        insert_msg(
            &archive,
            chat,
            "m1",
            "me@s.whatsapp.net",
            None,
            true,
            utc_ts(2026, 1, 1, 9, 0),
            &text("good morning ❤️🔥"),
            &[],
        );
        insert_msg(
            &archive,
            chat,
            "m2",
            "alice@s.whatsapp.net",
            Some("Alice"),
            false,
            utc_ts(2026, 1, 2, 22, 15),
            &Content::Image {
                caption: Some("nice pic 🔥".into()),
                media: dummy_media(),
                motion: None,
            },
            &[Reaction {
                sender: "me@s.whatsapp.net".into(),
                from_me: true,
                emoji: "❤️".into(),
            }],
        );
        insert_msg(
            &archive,
            chat,
            "m3",
            "bob@s.whatsapp.net",
            Some("Bob"),
            false,
            utc_ts(2026, 1, 2, 23, 0),
            &Content::Video {
                caption: None,
                media: dummy_media(),
                seconds: Some(12),
                gif: false,
                note: false,
            },
            &[],
        );
        insert_msg(
            &archive,
            chat,
            "m4",
            "me@s.whatsapp.net",
            None,
            true,
            utc_ts(2026, 1, 3, 14, 0),
            &Content::Sticker {
                media: dummy_media(),
                animated: false,
                audio: None,
            },
            &[],
        );
        // Call counted separately, revoked and timer skipped.
        insert_msg(
            &archive,
            chat,
            "m5",
            "alice@s.whatsapp.net",
            Some("Alice"),
            false,
            utc_ts(2026, 1, 5, 10, 0),
            &Content::Call {
                video: true,
                status: CallStatus::Answered,
                duration: 45,
                group: true,
                participants: Some(3),
            },
            &[],
        );
        insert_msg(
            &archive,
            chat,
            "m6",
            "bob@s.whatsapp.net",
            Some("Bob"),
            false,
            utc_ts(2026, 1, 5, 11, 0),
            &Content::Revoked,
            &[],
        );
        insert_msg(
            &archive,
            chat,
            "m7",
            "alice@s.whatsapp.net",
            Some("Alice"),
            false,
            utc_ts(2026, 1, 5, 12, 0),
            &Content::DisappearingTimer { seconds: 86400 },
            &[],
        );

        let all = archive.chat_wrapped_in(chat, None, &TimeZone::UTC).unwrap();
        assert_eq!(all.available_years, vec![2026, 2025]);
        assert_eq!(all.total_messages, 5);
        assert_eq!(all.sent_by_me, 2);
        assert_eq!(all.received, 3);
        assert_eq!(all.media_photos, 1);
        assert_eq!(all.media_videos, 1);
        assert_eq!(all.media_stickers, 1);
        assert_eq!(all.media_calls, 1);
        assert_eq!(all.total_reactions, 1);
        assert_eq!(all.longest_streak, 4); // Dec 31 -> Jan 3
        assert_eq!(all.night_owl_messages, 3); // Dec 31 23:30, Jan 2 22:15, Jan 2 23:00

        let y2026 = archive
            .chat_wrapped_in(chat, Some(2026), &TimeZone::UTC)
            .unwrap();
        assert_eq!(y2026.available_years, vec![2026, 2025]);
        assert_eq!(y2026.total_messages, 4);
        assert_eq!(y2026.longest_streak, 3);
        assert_eq!(y2026.streak_start, Some((2026, 1, 1)));
        assert_eq!(y2026.streak_end, Some((2026, 1, 3)));
        assert_eq!(
            y2026.busiest_day,
            Some(WrappedDay {
                year: 2026,
                month: 1,
                day: 2,
                count: 2,
            })
        );
        // Heart and fire both appear twice in 2026 (variation selector normalized).
        assert_eq!(y2026.top_emojis.len(), 2);
        assert_eq!(y2026.top_emojis[0].1, 2);
        assert_eq!(y2026.top_emojis[1].1, 2);
        // Sent words: "good morning" (2) + caption "nice pic" (2) = 4.
        assert_eq!(y2026.total_words, 4);
        assert_eq!(y2026.sent_words, 2);
        assert_eq!(y2026.received_words, 2);
        assert_eq!(y2026.top_senders.len(), 3);
        assert!(y2026.top_senders[0].from_me);
        assert_eq!(y2026.top_senders[0].count, 2);
    }
}
