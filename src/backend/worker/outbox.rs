//! A queue of individual text and sticker sends the reader already confirmed.
//! Uploads are safe to repeat. Socket writes are never replayed.

use super::*;
use crate::archive::outbox::Sticker;

#[derive(Default)]
pub(super) struct Outbox {
    entries: VecDeque<Entry>,
}

struct Entry {
    sequence: i64,
    chat: ChatId,
    id: String,
    phase: Phase,
}

enum Phase {
    /// A sticker is still being read from disk. Reserve click order so a
    /// following text in this chat can't pass it, even on a fast reconnect.
    Preparing,
    Waiting,
    Uploading,
    Uploaded(Vec<u8>),
    Writing,
}

impl Outbox {
    fn reserve(&mut self, chat: &str, id: &str) {
        self.entries.push_back(Entry {
            sequence: self.entries.back().map_or(1, |last| last.sequence + 1),
            chat: chat.to_owned(),
            id: id.to_owned(),
            phase: Phase::Preparing,
        });
    }

    pub(super) fn preparing(&self, id: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.id == id && matches!(e.phase, Phase::Preparing))
    }

    pub(super) fn cancel(&mut self, id: &str) {
        self.entries.retain(|e| e.id != id);
    }

    /// Keep the first uncompleted send in each chat ahead of its successors.
    fn ready(&self, canonical: impl Fn(&str) -> ChatId) -> Vec<(ChatId, String)> {
        const MAX_ACTIVE: usize = 4;
        let mut chats = HashSet::new();
        let mut ready = Vec::new();
        let mut busy = 0;
        for entry in &self.entries {
            let chat = canonical(&entry.chat);
            if !chats.insert(chat.clone()) {
                continue;
            }
            match entry.phase {
                Phase::Waiting | Phase::Uploaded(_) => ready.push((chat, entry.id.clone())),
                Phase::Uploading | Phase::Writing => busy += 1,
                Phase::Preparing => {}
            }
        }
        ready.truncate(MAX_ACTIVE.saturating_sub(busy));
        ready
    }

    pub(super) fn written(&mut self, id: &str) {
        self.entries
            .retain(|e| e.id != id || !matches!(e.phase, Phase::Writing));
    }
}

type DirectSend = (Arc<Client>, Jid);

impl Worker {
    pub(super) fn restore_outbox(&mut self) {
        match self.archive.queued_sends() {
            Ok(rows) => {
                self.outbox.entries = rows
                    .into_iter()
                    .map(|(sequence, chat, id)| Entry {
                        sequence,
                        chat,
                        id,
                        phase: Phase::Waiting,
                    })
                    .collect();
            }
            Err(_) => log::warn!("could not load the offline outbox"),
        }
    }

    /// Reserve a stable library-generated id before creating the local bubble.
    pub(super) fn composed_send(&mut self, chat: &str) -> Option<(String, Option<DirectSend>)> {
        let jid = Self::jid_of(chat)?;
        let destination = self.canonical_str(chat);
        let queued = self
            .outbox
            .entries
            .iter()
            .any(|e| self.canonical_str(&e.chat) == destination);
        if !queued
            && self.status.is_connected()
            && let Some(client) = self.connected_client()
        {
            return Some((
                client.generate_message_id().into_string(),
                Some((client, jid)),
            ));
        }
        if !self.destination_writable(chat)
            || matches!(
                self.status,
                LinkStatus::Unlinked { .. } | LinkStatus::LoggedOut | LinkStatus::KeyLost(_)
            )
            || (self.status.is_connected() && self.client.is_none())
        {
            return None;
        }
        let owner = Self::jid_of(self.me_pn.as_deref()?)?;
        let id = whatsapp_rust::request::RequestUtils::message_id_at(
            Some(&owner),
            crate::util::now().try_into().ok()?,
        );
        self.outbox.reserve(chat, &id);
        Some((id, None))
    }

    pub(super) fn store_queued(
        &mut self,
        row: Message,
        message: &wa::Message,
        sticker: Option<&Sticker>,
    ) -> bool {
        let id = row.id.clone();
        let Some(entry) = self.outbox.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        let sequence = entry.sequence;
        entry.phase = Phase::Waiting;
        if self.archive_message(
            row,
            Some(message.encode_to_vec()),
            None,
            false,
            Some((sequence, sticker)),
        ) {
            return true;
        }
        self.outbox.cancel(&id);
        false
    }

    /// One write at a time per chat. A slow sticker should not hold up other chats.
    pub(super) fn pump_outbox(&mut self) {
        if self.outbox.entries.is_empty()
            || !self.status.is_connected()
            || !self.privacy_ready
            || self.archive.in_batch()
        {
            return;
        }
        let Some(client) = self.connected_client() else {
            return;
        };
        let Some(owner) = client.pn().map(|pn| pn.to_non_ad_string()) else {
            return;
        };
        if self.me_pn.as_deref() != Some(&owner) {
            return;
        }
        let ready = self.outbox.ready(|chat| self.canonical_str(chat));
        for (chat, id) in ready {
            if !self.dispatch_queued(&client, &owner, &chat, &id) {
                self.fail_queued(&chat, &id);
            }
        }
    }

    pub(super) fn cancel_offline_send(&mut self, chat: &str, id: &str) -> bool {
        if !self.outbox.entries.iter().any(|entry| {
            entry.id == id
                && !matches!(entry.phase, Phase::Writing)
                && self.canonical_str(&entry.chat) == self.canonical_str(chat)
        }) {
            return false;
        }
        if self.delete_message_here(chat, id) == RemovalHere::Failed {
            self.fail_queued(chat, id);
        } else {
            self.outbox.cancel(id);
            self.awaiting_ack.remove(id);
        }
        true
    }

    fn fail_queued(&mut self, chat: &str, id: &str) {
        self.outbox.cancel(id);
        if self.archive.cancel_queued_send(id).is_err() {
            log::warn!("could not clear a cancelled offline send");
        }
        self.settle_unsent(chat, id);
    }

    /// Recheck the row and destination after reconnect and again after upload.
    fn dispatch_queued(&mut self, client: &Arc<Client>, owner: &str, chat: &str, id: &str) -> bool {
        let (Some(jid), Ok(Some(row))) = (Self::jid_of(chat), self.archive.message(chat, id))
        else {
            return false;
        };
        if !row.from_me
            || row.sender != owner
            || row.status != Delivery::Pending
            || !self.destination_writable(chat)
            || self.removal_requested(chat, id)
            || self.removed_from_chat(chat, id, row.timestamp)
        {
            return false;
        }
        let Some(entry) = self.outbox.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        let uploaded = matches!(entry.phase, Phase::Uploaded(_));
        let raw = match &mut entry.phase {
            Phase::Uploaded(bytes) => std::mem::take(bytes),
            Phase::Waiting => match self.archive.raw(chat, id) {
                Ok(Some(raw)) => raw,
                _ => return false,
            },
            _ => return false,
        };
        let Ok(mut message) = wa::Message::decode_from_slice(&raw) else {
            return false;
        };
        match row.content {
            Content::Sticker { .. } if !uploaded => {
                let Ok(Some(sticker)) = self.archive.queued_sticker(id) else {
                    return false;
                };
                entry.phase = Phase::Uploading;
                let session = self.account_session;
                let id = id.to_owned();
                let client = client.clone();
                let commands = self.commands.clone();
                tokio::spawn(async move {
                    let result = stickers::upload_queued(&client, sticker, message).await;
                    let _ = commands.send(Command::QueuedStickerUploaded {
                        session,
                        id,
                        result,
                    });
                });
                return true;
            }
            Content::Sticker { .. } | Content::Text { .. } => {}
            _ => return false,
        }
        entry.phase = Phase::Writing;
        let expiration = self.apply_ephemeral(chat, &mut message);
        if !matches!(
            self.archive
                .claim_queued_send(chat, id, owner, &message.encode_to_vec()),
            Ok(true)
        ) {
            return false;
        }
        self.awaiting_ack.insert(
            id.to_owned(),
            AwaitingAck::Message {
                chat: chat.to_owned(),
                written: None,
            },
        );
        tokio::spawn(send_outgoing(
            client.clone(),
            self.commands.clone(),
            chat.to_owned(),
            jid,
            id.to_owned(),
            message,
            expiration,
            None,
        ));
        true
    }

    pub(super) fn queued_sticker_uploaded(&mut self, id: &str, result: Result<Vec<u8>, String>) {
        let connected = self.connected_client().is_some() && self.status.is_connected();
        let Some(entry) = self
            .outbox
            .entries
            .iter_mut()
            .find(|e| e.id == id && matches!(e.phase, Phase::Uploading))
        else {
            return;
        };
        match result {
            Ok(raw) => entry.phase = Phase::Uploaded(raw),
            Err(_) if !connected => entry.phase = Phase::Waiting,
            Err(error) => {
                let chat = entry.chat.clone();
                self.fail_queued(&self.canonical_str(&chat), id);
                self.emit(Event::Error(failure_text(self.locale, &error)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::receipt_tests::{PEER, own_message, worker};
    use super::*;

    #[test]
    fn writes_and_uploads_are_serial_per_chat_even_after_a_privacy_id_merge() {
        let mut queue = Outbox::default();
        let canonical = |chat: &str| {
            if chat == "lid" {
                "peer".to_owned()
            } else {
                chat.to_owned()
            }
        };
        queue.reserve("lid", "first");
        queue.reserve("peer", "second");
        queue.reserve("other", "third");
        queue.entries[1].phase = Phase::Waiting;
        queue.entries[2].phase = Phase::Waiting;
        for phase in [Phase::Preparing, Phase::Uploading, Phase::Writing] {
            queue.entries[0].phase = phase;
            assert_eq!(
                queue.ready(canonical),
                vec![("other".into(), "third".into())]
            );
        }
        queue.written("first");
        assert_eq!(queue.ready(canonical)[0].1, "second");
    }

    #[test]
    fn offline_text_keeps_its_quote_and_survives_restart_without_replaying_other_pending_rows() {
        let (mut worker, _events, _commands, _wa) = worker();
        worker.status = LinkStatus::Connecting;
        worker.archive.ensure_chat(PEER, "fixture").unwrap();
        let original = wa::Message::text("original").encode_to_vec();
        worker
            .archive
            .insert_message(&own_message("original", 100), Some(&original))
            .unwrap();
        worker.store_message(
            Message {
                status: Delivery::Pending,
                ..own_message("uncertain", 101)
            },
            Some(original),
            None,
        );
        worker.send_text(
            PEER.into(),
            "first".into(),
            Some("original".into()),
            vec![],
            None,
        );
        worker.send_text(PEER.into(), "second".into(), None, vec![], None);
        worker.outbox = Outbox::default();
        worker.restore_outbox();
        assert_eq!(worker.outbox.entries.len(), 2);
        let first = &worker.outbox.entries[0];
        let second = &worker.outbox.entries[1];
        assert_ne!(first.id, second.id);
        for (entry, expected) in [(first, "first"), (second, "second")] {
            let row = worker.archive.message(PEER, &entry.id).unwrap().unwrap();
            assert_eq!(row.status, Delivery::Pending);
            assert_eq!(row.quoted.is_some(), expected == "first");
            assert!(matches!(row.content, Content::Text { text, .. } if text == expected));
            let raw = worker.archive.raw(PEER, &entry.id).unwrap().unwrap();
            assert!(wa::Message::decode_from_slice(&raw).is_ok());
        }
        worker.pump_outbox();
        assert_eq!(worker.archive.queued_sends().unwrap().len(), 2);
    }

    #[test]
    fn no_unlinked_or_unquotable_message_is_queued() {
        let (mut worker, _events, _commands, _wa) = worker();
        worker.status = LinkStatus::Connecting;
        worker.send_text(
            PEER.into(),
            "reply".into(),
            Some("missing".into()),
            vec![],
            None,
        );
        worker.status = LinkStatus::LoggedOut;
        worker.send_text(PEER.into(), "text".into(), None, vec![], None);
        assert!(worker.composed_send(PEER).is_none());
        assert!(worker.outbox.entries.is_empty());
        assert!(worker.archive.queued_sends().unwrap().is_empty());
    }

    #[tokio::test]
    async fn delete_for_me_cancels_a_queued_send_without_a_connection() {
        let (mut worker, _events, _commands, _wa) = worker();
        worker.status = LinkStatus::Connecting;
        worker.send_text(PEER.into(), "cancel".into(), None, vec![], None);
        let id = worker.outbox.entries[0].id.clone();
        worker
            .handle_command(Command::DeleteLocal {
                chat: PEER.into(),
                id: id.clone(),
            })
            .await;
        assert!(worker.outbox.entries.is_empty());
        assert!(worker.archive.message(PEER, &id).unwrap().is_none());
        assert!(worker.archive.queued_sends().unwrap().is_empty());
    }
}
