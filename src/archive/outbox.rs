//! Only explicit offline sends live here. Other pending messages might have
//! reached WhatsApp already, so they must never be replayed on startup.

use super::{Archive, Batch, Delivery, Message, params, status_rank};
use rusqlite::{OptionalExtension, Result};

pub(crate) struct Sticker {
    pub bytes: Vec<u8>,
    pub sound: Option<(Vec<u8>, String, Option<u32>)>,
}

impl Archive {
    pub(crate) fn enqueue_send(
        &self,
        message: &Message,
        raw: &[u8],
        sequence: i64,
        sticker: Option<&Sticker>,
    ) -> Result<()> {
        let batch = Batch::begin(&self.connection)?;
        self.insert_message(message, Some(raw))?;
        let sound = sticker.and_then(|s| s.sound.as_ref());
        let inserted = batch.execute(
            "INSERT INTO offline_outbox(sequence, chat, id, owner, sticker, sound, mime, seconds)
             SELECT ?1, chat, id, sender, ?5, ?6, ?7, ?8 FROM messages
             WHERE chat = ?2 AND id = ?3 AND from_me = 1 AND status = ?4 AND sender = ?9",
            params![
                sequence,
                message.chat,
                message.id,
                status_rank(Delivery::Pending),
                sticker.map(|s| &s.bytes),
                sound.map(|s| &s.0),
                sound.map(|s| &s.1),
                sound.and_then(|s| s.2),
                message.sender,
            ],
        )?;
        if inserted != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        batch.commit()
    }

    pub(crate) fn queued_sends(&self) -> Result<Vec<(i64, String, String)>> {
        let mut stmt = self
            .connection
            .prepare("SELECT sequence, chat, id FROM offline_outbox ORDER BY sequence")?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect()
    }

    /// The snapshot is inside the encrypted account archive. A later cache
    /// eviction or a change to the sticker pack cannot change what goes out.
    pub(crate) fn queued_sticker(&self, id: &str) -> Result<Option<Sticker>> {
        self.connection
            .query_row(
                "SELECT sticker, sound, mime, seconds FROM offline_outbox
             WHERE id = ?1 AND sticker IS NOT NULL",
                [id],
                |r| {
                    let sound = match r.get::<_, Option<Vec<u8>>>(1)? {
                        Some(bytes) => Some((bytes, r.get(2)?, r.get(3)?)),
                        None => None,
                    };
                    Ok(Sticker {
                        bytes: r.get(0)?,
                        sound,
                    })
                },
            )
            .optional()
    }

    pub(crate) fn cancel_queued_send(&self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM offline_outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Persist the final attachment keys and remove the replay permission in
    /// the same commit, before handing the message to the network.
    pub(crate) fn claim_queued_send(
        &self,
        chat: &str,
        id: &str,
        owner: &str,
        raw: &[u8],
    ) -> Result<bool> {
        let batch = Batch::begin(&self.connection)?;
        if batch.execute(
            "DELETE FROM offline_outbox WHERE chat = ?1 AND id = ?2 AND owner = ?3",
            params![chat, id, owner],
        )? != 1
        {
            return Ok(false);
        }
        if batch.execute(
            "UPDATE messages SET raw = ?4 WHERE chat = ?1 AND id = ?2 AND sender = ?3
             AND from_me = 1 AND status = ?5",
            params![chat, id, owner, raw, status_rank(Delivery::Pending)],
        )? != 1
        {
            return Ok(false);
        }
        batch.commit()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::tests::message;

    #[test]
    fn only_the_owner_can_claim_a_pending_row_and_only_once() {
        let archive = Archive::in_memory().unwrap();
        let row = message("peer", "one", 101, true);
        archive.enqueue_send(&row, b"before", 1, None).unwrap();
        assert!(
            !archive
                .claim_queued_send("peer", "one", "other", b"wrong")
                .unwrap()
        );
        assert!(
            !archive
                .claim_queued_send("other", "one", &row.sender, b"wrong")
                .unwrap()
        );
        assert!(
            archive
                .claim_queued_send("peer", "one", &row.sender, b"after")
                .unwrap()
        );
        assert!(
            !archive
                .claim_queued_send("peer", "one", &row.sender, b"again")
                .unwrap()
        );
        assert_eq!(archive.raw("peer", "one").unwrap().unwrap(), b"after");
        assert!(archive.queued_sends().unwrap().is_empty());
    }

    #[test]
    fn a_failed_final_write_keeps_the_original_queue_entry() {
        let archive = Archive::in_memory().unwrap();
        let row = message("peer", "one", 100, true);
        archive.enqueue_send(&row, b"before", 1, None).unwrap();
        archive
            .connection
            .execute_batch(
                "CREATE TRIGGER fail_write BEFORE UPDATE OF raw ON messages
             BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;",
            )
            .unwrap();
        assert!(
            archive
                .claim_queued_send("peer", "one", &row.sender, b"new")
                .is_err()
        );
        assert_eq!(archive.raw("peer", "one").unwrap().unwrap(), b"before");
        assert_eq!(archive.queued_sends().unwrap().len(), 1);
        archive.cancel_queued_send("one").unwrap();
        assert!(archive.queued_sends().unwrap().is_empty());
    }

    #[test]
    fn a_failed_enqueue_rolls_back_the_bubble_and_deletion_clears_its_snapshot() {
        let archive = Archive::in_memory().unwrap();
        let row = message("peer", "one", 100, true);
        let sticker = Sticker {
            bytes: vec![1, 2],
            sound: Some((vec![3], "audio/ogg".into(), Some(1))),
        };
        archive
            .enqueue_send(&row, b"body", 1, Some(&sticker))
            .unwrap();
        let next = message("peer", "two", 101, true);
        assert!(archive.enqueue_send(&next, b"other", 1, None).is_err());
        assert!(archive.message("peer", "two").unwrap().is_none());
        let snapshot = archive.queued_sticker("one").unwrap().unwrap();
        assert_eq!(snapshot.bytes, sticker.bytes);
        assert_eq!(snapshot.sound, sticker.sound);
        archive.delete_message("peer", "one").unwrap();
        assert!(archive.queued_sends().unwrap().is_empty());
        assert!(archive.queued_sticker("one").unwrap().is_none());
    }
}
