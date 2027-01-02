//! Optional two-way sync between an account's local private notes and a folder
//! of plain `.md` / `.txt` files (usable directly with Windows Notepad, VS Code,
//! Obsidian, or any text editor on Linux, Windows, and macOS).
//!
//! Only note titles, bodies, and checklists are written into the Markdown
//! files so they stay clean to edit. Note ids, colors, pins, tags, and sync
//! hashes live in a small hidden index file (`.niwami-notes-sync.json`) inside
//! the chosen folder.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::archive::Archive;
use crate::model::{Note, NoteColor, NoteTodo};

/// Hidden index file stored inside the chosen notes sync folder.
pub const INDEX_FILE: &str = ".niwami-notes-sync.json";
/// Skip unexpectedly large external text files so dropping a log never stalls sync.
const MAX_IMPORT_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum sanitized filename stem length in characters.
const MAX_STEM_CHARS: usize = 80;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct SyncIndex {
    #[serde(default)]
    entries: BTreeMap<String, SyncEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SyncEntry {
    file: String,
    last_db_hash: String,
    last_disk_hash: String,
    last_updated_at: i64,
}

fn normalize_text(raw: &str) -> String {
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    stripped.replace("\r\n", "\n").replace('\r', "\n")
}

/// Deterministic 64-bit FNV-1a hex digest for change detection.
fn content_hash(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Formats a [`Note`] as clean Markdown friendly to Windows 11 Notepad.
pub fn render_note(note: &Note) -> String {
    let mut parts: Vec<String> = Vec::new();
    let title = note.title.trim();
    if !title.is_empty() {
        parts.push(format!("# {title}"));
    }
    let body = normalize_text(&note.body);
    let body = body.trim_end_matches('\n');
    if !body.is_empty() {
        parts.push(body.to_owned());
    }
    if !note.todos.is_empty() {
        let mut lines = Vec::with_capacity(note.todos.len());
        for todo in &note.todos {
            let mark = if todo.done { 'x' } else { ' ' };
            let text = todo.text.replace(['\r', '\n'], " ");
            lines.push(format!("- [{mark}] {text}"));
        }
        parts.push(lines.join("\n"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        let mut out = parts.join("\n\n");
        out.push('\n');
        out
    }
}

/// Parses Markdown or plain text back into `(title, body, todos)`.
pub fn parse_note_content(raw: &str, fallback_title: &str) -> (String, String, Vec<NoteTodo>) {
    let normalized = normalize_text(raw);
    let lines: Vec<&str> = normalized.split('\n').collect();

    let mut start = 0;
    while start < lines.len() && lines[start].trim().is_empty() {
        start += 1;
    }

    let (title, body_start) = if let Some(first) = lines.get(start)
        && let Some(heading) = first.strip_prefix("# ")
    {
        let mut next = start + 1;
        if lines.get(next).is_some_and(|line| line.trim().is_empty()) {
            next += 1;
        }
        (heading.trim().to_owned(), next)
    } else {
        (fallback_title.trim().to_owned(), 0)
    };

    let mut end = lines.len();
    while end > body_start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }

    let mut todos_rev = Vec::new();
    while end > body_start {
        let line = lines[end - 1];
        if line.trim().is_empty() {
            if !todos_rev.is_empty() {
                break;
            }
            end -= 1;
            continue;
        }
        if let Some(todo) = parse_todo_line(line) {
            todos_rev.push(todo);
            end -= 1;
        } else {
            break;
        }
    }
    todos_rev.reverse();

    while end > body_start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let body = if body_start < end {
        lines[body_start..end].join("\n")
    } else {
        String::new()
    };

    (title, body, todos_rev)
}

fn parse_todo_line(line: &str) -> Option<NoteTodo> {
    let trimmed = line.trim_start();
    let rest = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))?;
    if let Some(text) = rest.strip_prefix("[ ] ") {
        Some(NoteTodo {
            text: text.to_owned(),
            done: false,
        })
    } else if let Some(text) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
        Some(NoteTodo {
            text: text.to_owned(),
            done: true,
        })
    } else if rest == "[ ]" {
        Some(NoteTodo {
            text: String::new(),
            done: false,
        })
    } else if rest == "[x]" || rest == "[X]" {
        Some(NoteTodo {
            text: String::new(),
            done: true,
        })
    } else {
        None
    }
}

fn sanitize_filename_stem(title: &str) -> String {
    let mut cleaned = String::with_capacity(title.len());
    let mut last_space = false;
    for ch in title.trim().chars() {
        let forbidden = matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            || ch.is_control();
        let ch = if forbidden { ' ' } else { ch };
        if ch.is_whitespace() {
            if !last_space && !cleaned.is_empty() {
                cleaned.push(' ');
                last_space = true;
            }
        } else {
            cleaned.push(ch);
            last_space = false;
        }
    }
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let mut stem: String = trimmed.chars().take(MAX_STEM_CHARS).collect();
    stem = stem.trim().trim_end_matches(['.', ' ']).to_owned();
    if stem.is_empty() {
        stem = "note".to_owned();
    }
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        format!("note-{stem}")
    } else {
        stem
    }
}

fn safe_entry_file(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
}

fn is_supported_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("txt"))
}

fn allocate_filename(title: &str, used_lower: &mut BTreeSet<String>) -> String {
    let stem = sanitize_filename_stem(title);
    for n in 1..10_000u32 {
        let candidate = if n == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem} ({n}).md")
        };
        let key = candidate.to_ascii_lowercase();
        if used_lower.insert(key) {
            return candidate;
        }
    }
    let fallback = format!("note-{}.md", crate::util::now());
    used_lower.insert(fallback.to_ascii_lowercase());
    fallback
}

fn load_index(folder: &Path) -> SyncIndex {
    let path = folder.join(INDEX_FILE);
    let Ok(bytes) = fs::read(path) else {
        return SyncIndex::default();
    };
    let mut index: SyncIndex = serde_json::from_slice(&bytes).unwrap_or_default();
    index.entries.retain(|_, entry| safe_entry_file(&entry.file));
    index
}

fn save_index(folder: &Path, index: &SyncIndex) -> io::Result<()> {
    let json = serde_json::to_string_pretty(index)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    atomic_write(&folder.join(INDEX_FILE), &json)
}

fn atomic_write(path: &Path, contents: &str) -> io::Result<()> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("note");
    let tmp = path.with_file_name(format!(".{file_name}.niwami.tmp"));
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.flush()?;
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        fs::write(path, contents.as_bytes())?;
    }
    Ok(())
}

fn file_mtime_secs(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(secs.min(i64::MAX as u64) as i64)
}

fn list_disk_files(folder: &Path) -> io::Result<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_IMPORT_BYTES {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if safe_entry_file(name) && is_supported_ext(&path) {
            files.insert(name.to_owned(), path);
        }
    }
    Ok(files)
}

/// Returns the mapped file path for a synced note if it currently exists on disk.
pub fn note_file_path(folder: &Path, id: &str) -> Option<PathBuf> {
    if !folder.is_dir() {
        return None;
    }
    let index = load_index(folder);
    let entry = index.entries.get(id)?;
    if !safe_entry_file(&entry.file) {
        return None;
    }
    let path = folder.join(&entry.file);
    path.is_file().then_some(path)
}

/// Writes one saved note to the sync folder and updates `.niwami-notes-sync.json`.
pub fn sync_single_note(folder: &Path, note: &Note) -> Result<(), String> {
    if !folder.is_dir() {
        return Err("Notes sync folder does not exist.".to_owned());
    }
    let mut index = load_index(folder);
    let mut used_lower: BTreeSet<String> = index
        .entries
        .values()
        .map(|entry| entry.file.to_ascii_lowercase())
        .collect();
    if let Ok(disk) = list_disk_files(folder) {
        for name in disk.keys() {
            used_lower.insert(name.to_ascii_lowercase());
        }
    }
    let file_name = match index.entries.get(&note.id) {
        Some(entry) if safe_entry_file(&entry.file) => entry.file.clone(),
        _ => allocate_filename(&note.title, &mut used_lower),
    };
    let rendered = render_note(note);
    let hash = content_hash(&rendered);
    atomic_write(&folder.join(&file_name), &rendered).map_err(|err| err.to_string())?;
    index.entries.insert(
        note.id.clone(),
        SyncEntry {
            file: file_name,
            last_db_hash: hash.clone(),
            last_disk_hash: hash,
            last_updated_at: note.updated_at,
        },
    );
    save_index(folder, &index).map_err(|err| err.to_string())
}

/// Deletes the mapped file for a note removed inside Niwami.
pub fn delete_single_note(folder: &Path, id: &str) {
    if !folder.is_dir() {
        return;
    }
    let mut index = load_index(folder);
    if let Some(entry) = index.entries.remove(id) {
        if safe_entry_file(&entry.file) {
            let path = folder.join(&entry.file);
            if let Err(err) = fs::remove_file(path)
                && err.kind() != io::ErrorKind::NotFound
            {
                log::warn!("could not delete synced note file: {err}");
            }
        }
        let _ = save_index(folder, &index);
    }
}

/// Performs a full two-way sync between `archive` notes and `.md`/`.txt` files in `folder`.
pub fn sync_folder(archive: &Archive, folder: &Path) -> Result<Vec<Note>, String> {
    if !folder.is_dir() {
        return Err("Notes sync folder does not exist.".to_owned());
    }
    let index = load_index(folder);
    let db_notes = archive.notes().map_err(|err| err.to_string())?;
    let mut disk_files = list_disk_files(folder).map_err(|err| err.to_string())?;
    let mut used_lower: BTreeSet<String> = disk_files
        .keys()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    for entry in index.entries.values() {
        used_lower.insert(entry.file.to_ascii_lowercase());
    }

    let now = crate::util::now();
    let mut live_ids: BTreeSet<String> = BTreeSet::new();
    let mut next_entries: BTreeMap<String, SyncEntry> = BTreeMap::new();

    for db_note in db_notes {
        live_ids.insert(db_note.id.clone());
        let db_text = render_note(&db_note);
        let db_hash = content_hash(&db_text);

        if let Some(entry) = index.entries.get(&db_note.id).cloned() {
            if let Some(path) = disk_files.remove(&entry.file) {
                let Ok(raw) = fs::read_to_string(&path) else {
                    next_entries.insert(db_note.id.clone(), entry);
                    continue;
                };
                let disk_norm = normalize_text(&raw);
                let disk_hash = content_hash(&disk_norm);
                let disk_mtime = file_mtime_secs(&path).unwrap_or(db_note.updated_at);
                let db_changed = db_hash != entry.last_db_hash;
                let disk_changed = disk_hash != entry.last_disk_hash;

                let write_db_to_disk = match (db_changed, disk_changed) {
                    (false, false) => None,
                    (true, false) => Some(true),
                    (false, true) => Some(false),
                    (true, true) => Some(disk_mtime <= db_note.updated_at),
                };

                match write_db_to_disk {
                    None => {
                        next_entries.insert(db_note.id.clone(), entry);
                    }
                    Some(true) => {
                        if atomic_write(&path, &db_text).is_ok() {
                            next_entries.insert(
                                db_note.id.clone(),
                                SyncEntry {
                                    file: entry.file,
                                    last_db_hash: db_hash.clone(),
                                    last_disk_hash: db_hash,
                                    last_updated_at: db_note.updated_at,
                                },
                            );
                        } else {
                            next_entries.insert(db_note.id.clone(), entry);
                        }
                    }
                    Some(false) => {
                        let stem = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&db_note.title);
                        let (title, body, todos) = parse_note_content(&disk_norm, stem);
                        let mut updated = db_note.clone();
                        updated.title = title;
                        updated.body = body;
                        updated.todos = todos;
                        updated.updated_at = if disk_mtime > 0 { disk_mtime } else { now };
                        if archive.save_note(&updated).is_ok() {
                            let new_db_hash = content_hash(&render_note(&updated));
                            next_entries.insert(
                                updated.id.clone(),
                                SyncEntry {
                                    file: entry.file,
                                    last_db_hash: new_db_hash,
                                    last_disk_hash: disk_hash,
                                    last_updated_at: updated.updated_at,
                                },
                            );
                        } else {
                            next_entries.insert(db_note.id.clone(), entry);
                        }
                    }
                }
            } else {
                // File was removed from the folder: mirror deletion into archive.
                let _ = archive.delete_note(&db_note.id);
            }
        } else {
            // New note created inside Niwami: export as a clean Markdown file.
            let file_name = allocate_filename(&db_note.title, &mut used_lower);
            let path = folder.join(&file_name);
            if atomic_write(&path, &db_text).is_ok() {
                next_entries.insert(
                    db_note.id.clone(),
                    SyncEntry {
                        file: file_name,
                        last_db_hash: db_hash.clone(),
                        last_disk_hash: db_hash,
                        last_updated_at: db_note.updated_at,
                    },
                );
            }
        }
    }

    // Notes removed inside Niwami since last sync: delete their mapped files.
    for (id, entry) in index.entries {
        if !live_ids.contains(&id)
            && !next_entries.contains_key(&id)
            && safe_entry_file(&entry.file)
        {
            let path = folder.join(&entry.file);
            if let Err(err) = fs::remove_file(path)
                && err.kind() != io::ErrorKind::NotFound
            {
                log::warn!("could not remove deleted synced note: {err}");
            }
        }
    }

    // Brand new `.md` / `.txt` files created in Notepad or another editor.
    let mut seq = 0u64;
    for (file_name, path) in disk_files {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let disk_norm = normalize_text(&raw);
        let disk_hash = content_hash(&disk_norm);
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("note");
        let (title, body, todos) = parse_note_content(&disk_norm, stem);
        let updated_at = file_mtime_secs(&path).unwrap_or(now);
        let mut id = format!("note-sync-{}", content_hash(&file_name));
        while live_ids.contains(&id) || next_entries.contains_key(&id) {
            seq += 1;
            id = format!("note-sync-{}-{seq}", content_hash(&file_name));
        }
        let note = Note {
            id: id.clone(),
            title,
            body,
            color: NoteColor::Green,
            pinned: false,
            tags: Vec::new(),
            todos,
            show_in_chat_list: false,
            updated_at,
        };
        if archive.save_note(&note).is_ok() {
            let db_hash = content_hash(&render_note(&note));
            live_ids.insert(id.clone());
            next_entries.insert(
                id,
                SyncEntry {
                    file: file_name,
                    last_db_hash: db_hash,
                    last_disk_hash: disk_hash,
                    last_updated_at: note.updated_at,
                },
            );
        }
    }

    let updated_index = SyncIndex {
        entries: next_entries,
    };
    save_index(folder, &updated_index).map_err(|err| err.to_string())?;
    archive.notes().map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_parses_markdown_roundtrip() {
        let note = Note {
            id: "n1".into(),
            title: "Belanja".into(),
            body: "Beli **roti** dan *susu*\nCatatan baris 2".into(),
            color: NoteColor::Amber,
            pinned: true,
            tags: vec!["personal".into()],
            todos: vec![
                NoteTodo {
                    text: "Telur".into(),
                    done: false,
                },
                NoteTodo {
                    text: "Kopi".into(),
                    done: true,
                },
            ],
            show_in_chat_list: false,
            updated_at: 100,
        };
        let md = render_note(&note);
        assert!(md.starts_with("# Belanja\n\n"));
        let (title, body, todos) = parse_note_content(&md.replace('\n', "\r\n"), "fallback");
        assert_eq!(title, "Belanja");
        assert_eq!(body, note.body);
        assert_eq!(todos, note.todos);
    }

    #[test]
    fn parses_plain_txt_without_heading_and_strips_bom() {
        let (title, body, todos) = parse_note_content("\u{feff}hello\r\nworld", "My File");
        assert_eq!(title, "My File");
        assert_eq!(body, "hello\nworld");
        assert!(todos.is_empty());
    }

    #[test]
    fn sanitizes_windows_names_and_reserved_words() {
        assert_eq!(sanitize_filename_stem("a<b>c:d/e\\f|g?h*i"), "a b c d e f g h i");
        assert_eq!(sanitize_filename_stem("CON"), "note-CON");
        assert_eq!(sanitize_filename_stem("   ... "), "note");
    }

    #[test]
    fn two_way_sync_exports_imports_updates_and_preserves_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::in_memory().unwrap();
        let initial = Note {
            id: "n1".into(),
            title: "Ide Niwami".into(),
            body: "Catatan awal".into(),
            color: NoteColor::Purple,
            pinned: true,
            tags: vec!["idea".into()],
            todos: vec![NoteTodo {
                text: "Test sync".into(),
                done: false,
            }],
            show_in_chat_list: false,
            updated_at: 100,
        };
        archive.save_note(&initial).unwrap();

        let after_export = sync_folder(&archive, dir.path()).unwrap();
        assert_eq!(after_export.len(), 1);
        let exported = dir.path().join("Ide Niwami.md");
        assert!(exported.is_file());

        // Edit in Notepad (CRLF) and create a brand new .txt note.
        fs::write(&exported, "# Ide Niwami\r\n\r\nDiubah di Notepad\r\n\r\n- [x] Test sync\r\n").unwrap();
        fs::write(dir.path().join("Catatan Luar.txt"), "Dari Notepad langsung").unwrap();

        let after_import = sync_folder(&archive, dir.path()).unwrap();
        assert_eq!(after_import.len(), 2);
        let updated = after_import.iter().find(|n| n.id == "n1").unwrap();
        assert_eq!(updated.body, "Diubah di Notepad");
        assert!(updated.todos[0].done);
        assert_eq!(updated.color, NoteColor::Purple);
        assert!(updated.pinned);
        assert_eq!(updated.tags, vec!["idea".to_owned()]);

        let imported = after_import
            .iter()
            .find(|n| n.title == "Catatan Luar")
            .unwrap();
        assert_eq!(imported.body, "Dari Notepad langsung");

        // Deleting a note file on disk removes it from archive.
        fs::remove_file(dir.path().join("Catatan Luar.txt")).unwrap();
        let after_delete = sync_folder(&archive, dir.path()).unwrap();
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].id, "n1");
    }
}
