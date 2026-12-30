//! Local `.txt` / `.zip` chat import picker, live preview builder, archive merge,
//! and per-batch undo handler.
use super::*;
use crate::archive::chat_import::{
    ParsedChat, build_preview_messages, parse_whatsapp_txt, scan_export_file,
};
use crate::model::ChatImportPreview;

fn pick_default_my_name(
    senders: &[(String, usize)],
    me_name: Option<&str>,
    chat_name: Option<&str>,
) -> String {
    if let Some(me) = me_name.map(str::trim).filter(|s| !s.is_empty())
        && let Some((found, _)) = senders
            .iter()
            .find(|(s, _)| s.trim().eq_ignore_ascii_case(me))
    {
        return found.clone();
    }
    for label in ["You", "Anda"] {
        if let Some((found, _)) = senders
            .iter()
            .find(|(s, _)| s.trim().eq_ignore_ascii_case(label))
        {
            return found.clone();
        }
    }
    if senders.len() == 2
        && let Some(peer) = chat_name.map(str::trim).filter(|s| !s.is_empty())
    {
        if senders[0].0.trim().eq_ignore_ascii_case(peer) {
            return senders[1].0.clone();
        }
        if senders[1].0.trim().eq_ignore_ascii_case(peer) {
            return senders[0].0.clone();
        }
    }
    senders
        .first()
        .map(|(s, _)| s.clone())
        .unwrap_or_default()
}

impl Worker {
    pub(super) fn pick_chat_import(&mut self, chat: ChatId) {
        let chat = self.canonical_str(&chat);
        if !self.privacy_ready
            || !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|c| !c.locked)
        {
            self.emit(Event::ChatImportPreview {
                result: Err(crate::i18n::gettext(
                    self.locale,
                    "This chat is not available for import",
                )
                .into_owned()),
            });
            return;
        }
        let commands = self.commands.clone();
        let locale = self.locale;
        tokio::task::spawn_blocking(move || {
            let picked = rfd::FileDialog::new()
                .set_title(crate::i18n::gettext(locale, "Import chat (.txt / .zip)"))
                .add_filter(
                    crate::i18n::gettext(locale, "WhatsApp chat export"),
                    &["txt", "zip"],
                )
                .pick_file();
            let result = match picked {
                None => Ok(None),
                Some(path) => scan_export_file(&path).map(|scan| {
                    let parsed = parse_whatsapp_txt(&scan.raw_txt);
                    let zip_media_matched = parsed
                        .messages
                        .iter()
                        .filter(|m| {
                            m.attachment
                                .as_deref()
                                .is_some_and(|att| scan.zip_entries.contains(&att.to_ascii_lowercase()))
                        })
                        .count();
                    Some(ChatImportPreview {
                        chat,
                        path,
                        file_name: scan.file_name,
                        is_zip: scan.is_zip,
                        senders: parsed.senders,
                        my_name: String::new(),
                        include_system: false,
                        total_messages: parsed.messages.len(),
                        media_messages: parsed.media_messages,
                        zip_media_matched,
                        system_messages: parsed.system_messages,
                        unrecognized_lines: parsed.unrecognized_lines,
                        estimated_duplicates: 0,
                        truncated_preview: false,
                        parsed_messages: parsed.messages,
                        zip_entries: scan.zip_entries,
                        preview_messages: Vec::new(),
                    })
                }),
            };
            let _ = commands.send(Command::ChatImportPicked { result });
        });
    }

    pub(super) fn chat_import_picked(&mut self, result: Result<Option<ChatImportPreview>, String>) {
        let enriched = match result {
            Ok(Some(mut preview)) => {
                let chat_name = self
                    .archive
                    .chat(&preview.chat)
                    .ok()
                    .flatten()
                    .map(|c| c.name);
                preview.my_name = pick_default_my_name(
                    &preview.senders,
                    self.me_name.as_deref(),
                    chat_name.as_deref(),
                );
                let parsed_tmp = ParsedChat {
                    messages: preview.parsed_messages.clone(),
                    senders: preview.senders.clone(),
                    media_messages: preview.media_messages,
                    system_messages: preview.system_messages,
                    unrecognized_lines: preview.unrecognized_lines,
                };
                preview.estimated_duplicates = self
                    .archive
                    .estimate_import_duplicates(
                        &preview.chat,
                        &parsed_tmp,
                        &preview.my_name,
                        preview.include_system,
                    )
                    .unwrap_or(0);
                let own_jid = self.me();
                let own_jid = if own_jid.is_empty() {
                    "me@s.whatsapp.net"
                } else {
                    own_jid.as_str()
                };
                let (preview_messages, truncated_preview) = build_preview_messages(
                    &preview.chat,
                    own_jid,
                    &preview.parsed_messages,
                    &preview.my_name,
                    preview.include_system,
                    &preview.zip_entries,
                );
                preview.preview_messages = preview_messages;
                preview.truncated_preview = truncated_preview;
                Ok(Some(preview))
            }
            other => other,
        };
        self.emit(Event::ChatImportPreview { result: enriched });
    }

    pub(super) fn emit_import_batch(&self, chat: &ChatId) {
        let batch = self.archive.latest_import_batch(chat).ok().flatten();
        self.emit(Event::ChatImportBatch {
            chat: chat.clone(),
            batch,
        });
    }

    pub(super) fn run_chat_import(
        &mut self,
        chat: ChatId,
        path: PathBuf,
        my_name: String,
        include_system: bool,
    ) {
        let chat = self.canonical_str(&chat);
        if !self.privacy_ready
            || !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|c| !c.locked)
        {
            self.emit(Event::ChatImportFinished {
                chat,
                result: Err(crate::i18n::gettext(
                    self.locale,
                    "This chat is not available for import",
                )
                .into_owned()),
            });
            return;
        }
        let own_jid = self.me();
        let own_jid = if own_jid.is_empty() {
            "me@s.whatsapp.net".to_owned()
        } else {
            own_jid
        };
        let media_cache_dir = self.dirs.media_cache_dir();
        let result = scan_export_file(&path).and_then(|scan| {
            let parsed = parse_whatsapp_txt(&scan.raw_txt);
            if parsed.messages.is_empty() {
                return Err(crate::i18n::gettext(
                    self.locale,
                    "No WhatsApp messages found in this file",
                )
                .into_owned());
            }
            self.archive
                .import_chat_export(
                    &chat,
                    &own_jid,
                    Some(&path),
                    &scan.file_name,
                    &parsed,
                    &my_name,
                    include_system,
                    Some(&media_cache_dir),
                )
                .map_err(|e| e.to_string())
        });
        if result.is_ok() {
            self.emit_chat(&chat);
            self.send_page(&chat, None);
            self.emit_import_batch(&chat);
        }
        self.emit(Event::ChatImportFinished { chat, result });
    }

    pub(super) fn undo_chat_import(&mut self, chat: ChatId, batch_id: String) {
        let chat = self.canonical_str(&chat);
        if !self.privacy_ready
            || !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|c| !c.locked)
        {
            self.emit(Event::ChatImportUndone {
                chat,
                batch_id,
                result: Err(crate::i18n::gettext(
                    self.locale,
                    "This chat is not available for import",
                )
                .into_owned()),
            });
            return;
        }
        let res = self.archive.undo_import_batch(&chat, &batch_id);
        let result = match res {
            Ok(removed) => {
                self.drop_cached_media(&removed.media_paths);
                if !batch_id.is_empty() && !batch_id.contains("..") && !batch_id.contains(['/', '\\']) {
                    let imported_dir = self.dirs.media_cache_dir().join("imported");
                    let batch_dir = imported_dir.join(&batch_id);
                    if batch_dir.starts_with(&imported_dir) {
                        let _ = std::fs::remove_dir_all(&batch_dir);
                    }
                }
                self.emit_chat(&chat);
                self.send_page(&chat, None);
                self.emit_import_batch(&chat);
                Ok(removed.removed_messages)
            }
            Err(error) => Err(error.to_string()),
        };
        self.emit(Event::ChatImportUndone {
            chat,
            batch_id,
            result,
        });
    }
}
