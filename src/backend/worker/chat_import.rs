//! Local `.txt` chat import picker and archive merge handler.
use super::*;
use crate::archive::chat_import::{MAX_IMPORT_BYTES, parse_whatsapp_txt};
use crate::model::ChatImportPreview;

fn read_export_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read file: {e}"))?;
    if !meta.is_file() {
        return Err("Selected path is not a regular file".to_owned());
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err("File is too large (max 64 MiB)".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read file: {e}"))?;
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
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
                .set_title(crate::i18n::gettext(locale, "Import chat (.txt)"))
                .add_filter(
                    crate::i18n::gettext(locale, "WhatsApp chat export"),
                    &["txt"],
                )
                .pick_file();
            let result = match picked {
                None => Ok(None),
                Some(path) => read_export_file(&path).map(|raw| {
                    let parsed = parse_whatsapp_txt(&raw);
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("chat.txt")
                        .to_owned();
                    Some(ChatImportPreview {
                        chat,
                        path,
                        file_name,
                        senders: parsed.senders,
                        total_messages: parsed.messages.len(),
                        media_messages: parsed.media_messages,
                        system_messages: parsed.system_messages,
                        unrecognized_lines: parsed.unrecognized_lines,
                    })
                }),
            };
            let _ = commands.send(Command::ChatImportPicked { result });
        });
    }

    pub(super) fn chat_import_picked(&mut self, result: Result<Option<ChatImportPreview>, String>) {
        self.emit(Event::ChatImportPreview { result });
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
        let result = read_export_file(&path).and_then(|raw| {
            let parsed = parse_whatsapp_txt(&raw);
            if parsed.messages.is_empty() {
                return Err(crate::i18n::gettext(
                    self.locale,
                    "No WhatsApp messages found in this file",
                )
                .into_owned());
            }
            self.archive
                .import_chat_txt(&chat, &own_jid, &parsed, &my_name, include_system)
                .map_err(|e| e.to_string())
        });
        if result.is_ok() {
            self.emit_chat(&chat);
            self.send_page(&chat, None);
        }
        self.emit(Event::ChatImportFinished { chat, result });
    }
}
