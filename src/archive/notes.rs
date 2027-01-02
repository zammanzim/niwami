//! Local private notes stored in encrypted `archive.db`.
//!
//! Notes belong strictly to this device and account; they are never synced to
//! WhatsApp or sent to any external service.

use rusqlite::{Result, params};

use super::Archive;
use crate::model::{Note, NoteColor, NoteTodo};

impl Archive {
    /// Returns all notes for this account: pinned first, then most recently updated.
    pub fn notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self.connection.prepare(
            "SELECT id, title, body, color, pinned, tags, todos, show_in_chat_list, updated_at
             FROM notes
             ORDER BY pinned DESC, updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let color_raw: String = row.get(3)?;
            let tags_json: String = row.get(5)?;
            let todos_json: String = row.get(6)?;
            Ok(Note {
                id: row.get(0)?,
                title: row.get(1)?,
                body: row.get(2)?,
                color: NoteColor::from_key(&color_raw),
                pinned: row.get::<_, i64>(4)? != 0,
                tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                todos: serde_json::from_str::<Vec<NoteTodo>>(&todos_json).unwrap_or_default(),
                show_in_chat_list: row.get::<_, i64>(7)? != 0,
                updated_at: row.get(8)?,
            })
        })?;
        rows.collect()
    }

    /// Inserts or updates one local note.
    pub fn save_note(&self, note: &Note) -> Result<()> {
        let tags_json = serde_json::to_string(&note.tags).unwrap_or_else(|_| "[]".into());
        let todos_json = serde_json::to_string(&note.todos).unwrap_or_else(|_| "[]".into());
        self.connection.execute(
            "INSERT INTO notes (id, title, body, color, pinned, tags, todos, show_in_chat_list, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 body = excluded.body,
                 color = excluded.color,
                 pinned = excluded.pinned,
                 tags = excluded.tags,
                 todos = excluded.todos,
                 show_in_chat_list = excluded.show_in_chat_list,
                 updated_at = excluded.updated_at",
            params![
                note.id,
                note.title,
                note.body,
                note.color.key(),
                i64::from(note.pinned),
                tags_json,
                todos_json,
                i64::from(note.show_in_chat_list),
                note.updated_at,
            ],
        )?;
        Ok(())
    }

    /// Permanently removes one local note by id.
    pub fn delete_note(&self, id: &str) -> Result<()> {
        self.connection
            .execute("DELETE FROM notes WHERE id = ?1", params![id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_notes_order_and_deletes() {
        let archive = Archive::in_memory().unwrap();
        assert!(archive.notes().unwrap().is_empty());

        let first = Note {
            id: "n1".into(),
            title: "Groceries".into(),
            body: "Check fridge".into(),
            color: NoteColor::Green,
            pinned: false,
            tags: vec!["personal".into()],
            todos: vec![NoteTodo {
                text: "Eggs".into(),
                done: true,
            }],
            show_in_chat_list: true,
            updated_at: 100,
        };
        let mut second = Note {
            id: "n2".into(),
            title: "Ideas".into(),
            body: "Niwami features".into(),
            color: NoteColor::Blue,
            pinned: true,
            tags: vec!["idea".into()],
            todos: Vec::new(),
            show_in_chat_list: false,
            updated_at: 50,
        };
        archive.save_note(&first).unwrap();
        archive.save_note(&second).unwrap();

        let listed = archive.notes().unwrap();
        assert_eq!(listed.len(), 2);
        // Pinned note comes first even with older timestamp.
        assert_eq!(listed[0].id, "n2");
        assert_eq!(listed[0].color, NoteColor::Blue);
        assert_eq!(listed[1].id, "n1");
        assert!(listed[1].show_in_chat_list);
        assert!(!listed[0].show_in_chat_list);
        assert_eq!(listed[1].todos.len(), 1);
        assert!(listed[1].todos[0].done);

        second.title = "Updated Ideas".into();
        second.updated_at = 200;
        archive.save_note(&second).unwrap();
        assert_eq!(archive.notes().unwrap()[0].title, "Updated Ideas");

        archive.delete_note("n2").unwrap();
        let remaining = archive.notes().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "n1");

        archive.clear().unwrap();
        assert!(archive.notes().unwrap().is_empty());
    }
}
