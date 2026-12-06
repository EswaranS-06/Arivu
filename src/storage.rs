use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Transaction, ffi::sqlite3_auto_extension, params};
use serde::Serialize;
use sqlite_vec::sqlite3_vec_init;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, Once};
use zerocopy::IntoBytes;

static VEC_INIT: Once = Once::new();

pub fn register_sqlite_vec() {
    VEC_INIT.call_once(|| unsafe {
        sqlite3_auto_extension(Some(std::mem::transmute(sqlite3_vec_init as *const ())));
    });
}

#[derive(Clone, Debug)]
pub struct NewChunk {
    pub section: String,
    pub content: String,
    pub summary: String,
    pub fts_content: String,
    pub token_count: usize,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SaveResult {
    pub id: i64,
    pub title: String,
    pub updated_existing: bool,
    pub chunks_stored: usize,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing)]
    pub deleted_chunk_ids: Vec<i64>,
    #[serde(skip_serializing)]
    pub inserted_chunk_ids: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NoteDetail {
    pub id: i64,
    pub title: String,
    pub note_type: String,
    pub tags: Vec<String>,
    pub section: String,
    pub markdown: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct NoteSummary {
    pub id: i64,
    pub title: String,
    pub note_type: String,
    pub tags: Vec<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug)]
pub struct SearchCandidate {
    pub chunk_id: i64,
    pub note_id: i64,
    pub title: String,
    pub note_type: String,
    pub status: String,
    pub section: String,
    pub summary: String,
    pub content: String,
    pub token_count: usize,
    pub fts_rank: Option<f64>,
    pub vec_distance: Option<f64>,
    pub qdrant_score: Option<f32>,
}

pub struct Storage {
    conn: Mutex<Connection>,
}

impl Storage {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        Self::open_with_model(db_path, "bge-small", 384)
    }

    pub fn open_with_dim(db_path: &Path, vector_dim: usize) -> Result<Self, String> {
        let model_name = match vector_dim {
            384 => "bge-small",
            768 => "bge-base",
            1024 => "bge-m3",
            _ => "custom",
        };
        Self::open_with_model(db_path, model_name, vector_dim)
    }

    pub fn open_with_model(
        db_path: &Path,
        model_name: &str,
        vector_dim: usize,
    ) -> Result<Self, String> {
        register_sqlite_vec();
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create data dir: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }

        let conn = Connection::open(db_path).map_err(|e| format!("open sqlite: {e}"))?;
        #[cfg(unix)]
        if db_path.exists() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
        }

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("sqlite pragmas: {e}"))?;

        Self::init_schema(&conn, vector_dim)?;
        Self::check_or_init_meta(&conn, model_name, vector_dim)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn check_or_init_meta(
        conn: &Connection,
        model_name: &str,
        vector_dim: usize,
    ) -> Result<(), String> {
        let db_model: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'embed_model'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("read meta embed_model: {e}"))?;
        let db_dim: Option<usize> = conn
            .query_row("SELECT value FROM meta WHERE key = 'vector_dim'", [], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .map_err(|e| format!("read meta vector_dim: {e}"))?
            .and_then(|s| s.parse().ok());

        if let (Some(m), Some(d)) = (db_model, db_dim) {
            if m != model_name || d != vector_dim {
                return Err(format!(
                    "DB model mismatch: DB uses '{m}' (dim={d}), but EMBED_MODEL='{model_name}' (dim={vector_dim}). Run `second-brain reindex` first."
                ));
            }
            return Ok(());
        }

        let has_notes: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0))
            .unwrap_or(0);
        if has_notes > 0 && vector_dim != 384 {
            return Err(format!(
                "DB model mismatch: legacy DB uses 'bge-small' (dim=384), but EMBED_MODEL='{model_name}' (dim={vector_dim}). Run `second-brain reindex` first."
            ));
        }

        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('embed_model', ?1)",
            [model_name],
        )
        .map_err(|e| format!("write meta model: {e}"))?;
        conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('vector_dim', ?1)",
            [vector_dim.to_string()],
        )
        .map_err(|e| format!("write meta dim: {e}"))?;
        Ok(())
    }

    pub fn list_notes_for_reindex(
        db_path: &Path,
    ) -> Result<Vec<(i64, String, String, String)>, String> {
        register_sqlite_vec();
        let conn =
            Connection::open(db_path).map_err(|e| format!("open sqlite for reindex: {e}"))?;
        let mut stmt = conn
            .prepare("SELECT id, title, tags, markdown FROM notes WHERE archived = 0 AND status != 'deprecated'")
            .map_err(|e| format!("prep reindex list: {e}"))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| format!("query reindex list: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect reindex list: {e}"))?;
        Ok(rows)
    }

    pub fn apply_reindex(
        db_path: &Path,
        model_name: &str,
        vector_dim: usize,
        items: &[(i64, String, String, Vec<NewChunk>)],
    ) -> Result<(), String> {
        register_sqlite_vec();
        let mut conn =
            Connection::open(db_path).map_err(|e| format!("open sqlite for apply_reindex: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("reindex pragmas: {e}"))?;
        Self::migrate_notes_columns(&conn)?;

        let tx = conn
            .transaction()
            .map_err(|e| format!("begin reindex tx: {e}"))?;
        tx.execute_batch(&format!(
            "DROP TABLE IF EXISTS chunks_vec;
             CREATE VIRTUAL TABLE chunks_vec USING vec0(embedding float[{vector_dim}]);
             DELETE FROM chunks_fts;
             DELETE FROM chunks;
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);"
        ))
        .map_err(|e| format!("recreate chunks_vec: {e}"))?;

        for (note_id, title, tags_json, chunks) in items {
            let tags: Vec<String> = serde_json::from_str(tags_json).unwrap_or_default();
            let tags_flat = tags.join(" ");
            Self::insert_note_chunks(&tx, *note_id, title, &tags_flat, chunks, true)?;
        }

        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('embed_model', ?1)",
            [model_name],
        )
        .map_err(|e| format!("update meta model: {e}"))?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('vector_dim', ?1)",
            [vector_dim.to_string()],
        )
        .map_err(|e| format!("update meta dim: {e}"))?;
        tx.commit().map_err(|e| format!("commit reindex: {e}"))?;
        Ok(())
    }

    pub fn get_import_state(
        &self,
        user_id: &str,
    ) -> Result<HashMap<String, (i64, String)>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT title, id, content_hash FROM notes
                 WHERE user_id = ?1 AND archived = 0 AND status != 'deprecated'",
            )
            .map_err(|e| format!("prep import state: {e}"))?;
        let mut out = HashMap::new();
        let rows = stmt
            .query_map([user_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("query import state: {e}"))?;
        for row in rows {
            let (t, id, h) = row.map_err(|e| format!("row import state: {e}"))?;
            out.insert(t.to_lowercase(), (id, h));
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn import_upsert_note(
        &self,
        user_id: &str,
        title: &str,
        note_type: &str,
        tags: &[String],
        extra_fts_terms: &str,
        markdown: &str,
        content_hash: &str,
        chunks: &[NewChunk],
    ) -> Result<(i64, bool), String> {
        let res = self.save_note_with_meta(
            user_id,
            None,
            title,
            note_type,
            tags,
            markdown,
            chunks,
            true,
            "canonical",
            "notion-import",
            None,
            None,
            None,
            None,
        )?;
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "UPDATE notes SET content_hash = ?1, missing_in_export = 0 WHERE id = ?2",
            params![content_hash, res.id],
        )
        .map_err(|e| format!("update content_hash: {e}"))?;
        if !extra_fts_terms.trim().is_empty() {
            let combined_tags = if tags.is_empty() {
                extra_fts_terms.trim().to_string()
            } else {
                format!("{} {}", tags.join(" "), extra_fts_terms.trim())
            };
            conn.execute(
                "UPDATE chunks_fts SET tags = ?1 WHERE rowid IN (SELECT id FROM chunks WHERE note_id = ?2)",
                params![combined_tags, res.id],
            )
            .map_err(|e| format!("update fts extra terms: {e}"))?;
        }
        Ok((res.id, res.updated_existing))
    }

    pub fn mark_missing_in_export(
        &self,
        user_id: &str,
        present_titles_lower: &[String],
    ) -> Result<Vec<String>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title FROM notes
                 WHERE user_id = ?1 AND archived = 0 AND status != 'deprecated' AND source = 'notion-import' AND missing_in_export = 0",
            )
            .map_err(|e| format!("prep missing check: {e}"))?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([user_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| format!("query missing: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect missing: {e}"))?;
        drop(stmt);

        let present: std::collections::HashSet<&str> =
            present_titles_lower.iter().map(String::as_str).collect();
        let mut missing_titles = Vec::new();
        for (id, title) in rows {
            if !present.contains(title.to_lowercase().as_str()) {
                conn.execute("UPDATE notes SET missing_in_export = 1 WHERE id = ?1", [id])
                    .map_err(|e| format!("mark missing: {e}"))?;
                missing_titles.push(title);
            }
        }
        Ok(missing_titles)
    }

    fn init_schema(conn: &Connection, vector_dim: usize) -> Result<(), String> {
        let ddl = format!(
            "CREATE TABLE IF NOT EXISTS notes (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                user_id TEXT NOT NULL DEFAULT 'default',
                title TEXT NOT NULL,
                note_type TEXT NOT NULL,
                tags TEXT NOT NULL,
                markdown TEXT NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                valid_from TEXT NOT NULL DEFAULT '',
                valid_to TEXT,
                status TEXT NOT NULL DEFAULT 'canonical',
                source TEXT NOT NULL DEFAULT 'unknown',
                supersedes_id INTEGER,
                content_hash TEXT NOT NULL DEFAULT '',
                missing_in_export INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS note_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                title TEXT NOT NULL,
                note_type TEXT NOT NULL,
                tags TEXT NOT NULL,
                markdown TEXT NOT NULL,
                saved_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS chunks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
                section TEXT NOT NULL,
                summary TEXT NOT NULL DEFAULT '',
                content TEXT NOT NULL,
                token_count INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chunks_note_id ON chunks(note_id);

            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(
                content, section, title, tags, tokenize='unicode61'
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS chunks_vec USING vec0(
                embedding float[{vector_dim}]
            );

            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );"
        );
        conn.execute_batch(&ddl)
            .map_err(|e| format!("init schema: {e}"))?;
        Self::migrate_notes_columns(conn)?;
        conn.execute_batch(
            "DROP INDEX IF EXISTS idx_notes_active_title;
             CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_active_title
                 ON notes(user_id, title) WHERE archived = 0 AND status != 'deprecated';",
        )
        .map_err(|e| format!("create active title index: {e}"))
    }

    fn migrate_notes_columns(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(notes)")
            .map_err(|e| format!("pragma table_info: {e}"))?;
        let existing: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| format!("read table_info: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect table_info: {e}"))?;
        drop(stmt);

        let alters = [
            (
                "user_id",
                "ALTER TABLE notes ADD COLUMN user_id TEXT NOT NULL DEFAULT 'default'",
            ),
            (
                "valid_from",
                "ALTER TABLE notes ADD COLUMN valid_from TEXT NOT NULL DEFAULT ''",
            ),
            ("valid_to", "ALTER TABLE notes ADD COLUMN valid_to TEXT"),
            (
                "status",
                "ALTER TABLE notes ADD COLUMN status TEXT NOT NULL DEFAULT 'canonical'",
            ),
            (
                "source",
                "ALTER TABLE notes ADD COLUMN source TEXT NOT NULL DEFAULT 'unknown'",
            ),
            (
                "supersedes_id",
                "ALTER TABLE notes ADD COLUMN supersedes_id INTEGER",
            ),
            (
                "content_hash",
                "ALTER TABLE notes ADD COLUMN content_hash TEXT NOT NULL DEFAULT ''",
            ),
            (
                "missing_in_export",
                "ALTER TABLE notes ADD COLUMN missing_in_export INTEGER NOT NULL DEFAULT 0",
            ),
        ];
        for (col, sql) in alters {
            if !existing.iter().any(|c| c == col) {
                conn.execute_batch(sql)
                    .map_err(|e| format!("migrate column {col}: {e}"))?;
            }
        }
        conn.execute(
            "UPDATE notes SET valid_from = created_at WHERE valid_from = ''",
            [],
        )
        .map_err(|e| format!("backfill valid_from: {e}"))?;

        let mut cstmt = conn
            .prepare("PRAGMA table_info(chunks)")
            .map_err(|e| format!("pragma table_info chunks: {e}"))?;
        let c_existing: Vec<String> = cstmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| format!("read chunks table_info: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect chunks table_info: {e}"))?;
        drop(cstmt);
        if !c_existing.is_empty() && !c_existing.iter().any(|c| c == "summary") {
            conn.execute_batch("ALTER TABLE chunks ADD COLUMN summary TEXT NOT NULL DEFAULT ''")
                .map_err(|e| format!("migrate chunks.summary: {e}"))?;
        }
        Ok(())
    }

    fn delete_note_chunks(tx: &Transaction<'_>, note_id: i64) -> Result<Vec<i64>, String> {
        let mut stmt = tx
            .prepare("SELECT id FROM chunks WHERE note_id = ?1")
            .map_err(|e| format!("prepare chunk ids: {e}"))?;
        let ids: Vec<i64> = stmt
            .query_map([note_id], |row| row.get(0))
            .map_err(|e| format!("query chunk ids: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect chunk ids: {e}"))?;
        drop(stmt);

        for cid in &ids {
            tx.execute("DELETE FROM chunks_fts WHERE rowid = ?1", [cid])
                .map_err(|e| format!("delete fts: {e}"))?;
            tx.execute("DELETE FROM chunks_vec WHERE rowid = ?1", [cid])
                .map_err(|e| format!("delete vec: {e}"))?;
        }
        tx.execute("DELETE FROM chunks WHERE note_id = ?1", [note_id])
            .map_err(|e| format!("delete chunks: {e}"))?;
        Ok(ids)
    }

    fn insert_note_chunks(
        tx: &Transaction<'_>,
        note_id: i64,
        title: &str,
        tags_str: &str,
        chunks: &[NewChunk],
        write_sqlite_vec: bool,
    ) -> Result<Vec<i64>, String> {
        let mut ins_chunk = tx
            .prepare(
                "INSERT INTO chunks (note_id, section, summary, content, token_count)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|e| format!("prep ins chunk: {e}"))?;
        let mut ins_fts = tx
            .prepare(
                "INSERT INTO chunks_fts (rowid, content, section, title, tags)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(|e| format!("prep ins fts: {e}"))?;
        let mut ins_vec = tx
            .prepare("INSERT INTO chunks_vec (rowid, embedding) VALUES (?1, ?2)")
            .map_err(|e| format!("prep ins vec: {e}"))?;

        let mut inserted_ids = Vec::with_capacity(chunks.len());
        for ch in chunks {
            ins_chunk
                .execute(params![
                    note_id,
                    ch.section,
                    ch.summary,
                    ch.content,
                    ch.token_count as i64
                ])
                .map_err(|e| format!("insert chunk: {e}"))?;
            let chunk_id = tx.last_insert_rowid();
            inserted_ids.push(chunk_id);
            ins_fts
                .execute(params![
                    chunk_id,
                    ch.fts_content,
                    ch.section,
                    title,
                    tags_str
                ])
                .map_err(|e| format!("insert fts: {e}"))?;
            if write_sqlite_vec {
                ins_vec
                    .execute(params![chunk_id, ch.embedding.as_slice().as_bytes()])
                    .map_err(|e| format!("insert vec: {e}"))?;
            }
        }
        Ok(inserted_ids)
    }

    pub fn save_note(
        &self,
        title: &str,
        note_type: &str,
        tags: &[String],
        markdown: &str,
        chunks: &[NewChunk],
    ) -> Result<SaveResult, String> {
        self.save_note_for_user(
            "default", None, title, note_type, tags, markdown, chunks, true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_note_for_user(
        &self,
        user_id: &str,
        id_opt: Option<i64>,
        title: &str,
        note_type: &str,
        tags: &[String],
        markdown: &str,
        chunks: &[NewChunk],
        write_sqlite_vec: bool,
    ) -> Result<SaveResult, String> {
        self.save_note_with_meta(
            user_id,
            id_opt,
            title,
            note_type,
            tags,
            markdown,
            chunks,
            write_sqlite_vec,
            "canonical",
            "unknown",
            None,
            None,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_note_with_meta(
        &self,
        user_id: &str,
        id_opt: Option<i64>,
        title: &str,
        note_type: &str,
        tags: &[String],
        markdown: &str,
        chunks: &[NewChunk],
        write_sqlite_vec: bool,
        status: &str,
        source: &str,
        supersedes_id: Option<i64>,
        valid_from: Option<&str>,
        valid_to: Option<&str>,
        notice: Option<String>,
    ) -> Result<SaveResult, String> {
        let now = Utc::now().to_rfc3339();
        let vf = valid_from.unwrap_or(&now);
        let tags_json = serde_json::to_string(tags).map_err(|e| format!("tags json: {e}"))?;
        let tags_flat = tags.join(" ");

        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("begin tx: {e}"))?;

        let existing: Option<(i64, String, String, String, String)> = if let Some(target_id) =
            id_opt
        {
            let row = tx
                .query_row(
                    "SELECT id, title, note_type, tags, markdown
                     FROM notes WHERE id = ?1 AND user_id = ?2 AND archived = 0",
                    params![target_id, user_id],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| format!("lookup id: {e}"))?;
            if row.is_none() {
                return Err(format!("Active note {target_id} not found"));
            }
            row
        } else if supersedes_id.is_some() {
            None
        } else {
            tx.query_row(
                "SELECT id, title, note_type, tags, markdown
                 FROM notes WHERE user_id = ?1 AND title = ?2 AND archived = 0 AND status != 'deprecated'",
                params![user_id, title],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(|e| format!("lookup title: {e}"))?
        };

        let mut deleted_chunk_ids = Vec::new();
        if let Some(sup_id) = supersedes_id {
            let old_row: Option<(String, String, String, String)> = tx
                .query_row(
                    "SELECT title, note_type, tags, markdown
                     FROM notes WHERE id = ?1 AND user_id = ?2 AND archived = 0",
                    params![sup_id, user_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(|e| format!("lookup supersedes id: {e}"))?;
            let (old_t, old_tp, old_tg, old_md) =
                old_row.ok_or_else(|| format!("Active note {sup_id} not found to supersede"))?;

            tx.execute(
                "INSERT INTO note_history (note_id, title, note_type, tags, markdown, saved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![sup_id, old_t, old_tp, old_tg, old_md, now],
            )
            .map_err(|e| format!("insert supersede history: {e}"))?;

            tx.execute(
                "UPDATE notes SET valid_to = ?1, status = 'deprecated', updated_at = ?1 WHERE id = ?2",
                params![now, sup_id],
            )
            .map_err(|e| format!("deprecate superseded note: {e}"))?;

            deleted_chunk_ids = Self::delete_note_chunks(&tx, sup_id)?;
        }

        let (note_id, updated_existing) = if let Some((id, old_title, old_type, old_tags, old_md)) =
            existing
        {
            tx.execute(
                "INSERT INTO note_history (note_id, title, note_type, tags, markdown, saved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, old_title, old_type, old_tags, old_md, now],
            )
            .map_err(|e| format!("insert history: {e}"))?;

            tx.execute(
                "UPDATE notes SET title = ?1, note_type = ?2, tags = ?3, markdown = ?4, updated_at = ?5, status = ?6, source = ?7
                 WHERE id = ?8",
                params![title, note_type, tags_json, markdown, now, status, source, id],
            )
            .map_err(|e| format!("update note: {e}"))?;

            deleted_chunk_ids.extend(Self::delete_note_chunks(&tx, id)?);
            (id, true)
        } else {
            tx.execute(
                "INSERT INTO notes (user_id, title, note_type, tags, markdown, archived, created_at, updated_at, valid_from, valid_to, status, source, supersedes_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![user_id, title, note_type, tags_json, markdown, now, now, vf, valid_to, status, source, supersedes_id],
            )
            .map_err(|e| format!("insert note: {e}"))?;
            (tx.last_insert_rowid(), false)
        };

        let inserted_chunk_ids =
            Self::insert_note_chunks(&tx, note_id, title, &tags_flat, chunks, write_sqlite_vec)?;
        tx.commit().map_err(|e| format!("commit save: {e}"))?;

        Ok(SaveResult {
            id: note_id,
            title: title.to_string(),
            updated_existing,
            chunks_stored: chunks.len(),
            status: status.to_string(),
            notice,
            deleted_chunk_ids,
            inserted_chunk_ids,
        })
    }

    pub fn has_active_title(&self, user_id: &str, title: &str) -> Result<bool, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT id FROM notes WHERE user_id = ?1 AND title = ?2 AND archived = 0 AND status != 'deprecated'",
                params![user_id, title],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("has_active_title: {e}"))?;
        Ok(exists.is_some())
    }

    pub fn find_similar_active_notes(
        &self,
        user_id: &str,
        query_vecs: &[&[f32]],
        top_k: usize,
    ) -> Result<Vec<(i64, String, f32)>, String> {
        if query_vecs.is_empty() {
            return Ok(Vec::new());
        }
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let mut best_by_note: HashMap<i64, (String, f32)> = HashMap::new();
        let mut stmt = conn
            .prepare(
                "SELECT c.note_id, n.title, v.distance
                 FROM chunks_vec v
                 JOIN chunks c ON c.id = v.rowid
                 JOIN notes n ON n.id = c.note_id
                 WHERE v.embedding MATCH ?1 AND k = ?2
                   AND n.archived = 0 AND n.status != 'deprecated'
                   AND (n.valid_to IS NULL OR n.valid_to > ?3)
                   AND n.user_id = ?4
                 ORDER BY v.distance",
            )
            .map_err(|e| format!("prep sim check: {e}"))?;

        for qv in query_vecs {
            let rows = stmt
                .query_map(params![qv.as_bytes(), top_k as i64, now, user_id], |r| {
                    let nid: i64 = r.get(0)?;
                    let title: String = r.get(1)?;
                    let dist: f64 = r.get(2)?;
                    let cos_sim = (1.0 - (dist * dist) / 2.0) as f32;
                    Ok((nid, title, cos_sim))
                })
                .map_err(|e| format!("run sim check: {e}"))?;
            for row in rows {
                let (nid, title, sim) = row.map_err(|e| format!("row sim: {e}"))?;
                best_by_note
                    .entry(nid)
                    .and_modify(|e| {
                        if sim > e.1 {
                            e.1 = sim;
                        }
                    })
                    .or_insert((title, sim));
            }
        }
        let mut out: Vec<(i64, String, f32)> = best_by_note
            .into_iter()
            .map(|(nid, (t, s))| (nid, t, s))
            .collect();
        out.sort_by(|a, b| b.2.total_cmp(&a.2));
        Ok(out)
    }

    pub fn update_note(
        &self,
        id: i64,
        markdown: &str,
        chunks: &[NewChunk],
    ) -> Result<SaveResult, String> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("begin tx: {e}"))?;

        let existing: Option<(String, String, String, String)> = tx
            .query_row(
                "SELECT title, note_type, tags, markdown
                 FROM notes WHERE id = ?1 AND archived = 0",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|e| format!("lookup note id: {e}"))?;

        let (title, note_type, tags_json, old_md) =
            existing.ok_or_else(|| format!("Active note {id} not found"))?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let tags_flat = tags.join(" ");

        tx.execute(
            "INSERT INTO note_history (note_id, title, note_type, tags, markdown, saved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, title, note_type, tags_json, old_md, now],
        )
        .map_err(|e| format!("insert history: {e}"))?;

        tx.execute(
            "UPDATE notes SET markdown = ?1, updated_at = ?2 WHERE id = ?3",
            params![markdown, now, id],
        )
        .map_err(|e| format!("update note: {e}"))?;

        let deleted_chunk_ids = Self::delete_note_chunks(&tx, id)?;
        let inserted_chunk_ids =
            Self::insert_note_chunks(&tx, id, &title, &tags_flat, chunks, true)?;
        tx.commit().map_err(|e| format!("commit update: {e}"))?;

        Ok(SaveResult {
            id,
            title,
            updated_existing: true,
            chunks_stored: chunks.len(),
            status: "canonical".to_string(),
            notice: None,
            deleted_chunk_ids,
            inserted_chunk_ids,
        })
    }

    pub fn forget_note(&self, id: i64) -> Result<bool, String> {
        let (archived, _) = self.forget_note_for_user("default", id)?;
        Ok(archived)
    }

    pub fn forget_note_for_user(&self, user_id: &str, id: i64) -> Result<(bool, Vec<i64>), String> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("begin tx: {e}"))?;

        let changed = tx
            .execute(
                "UPDATE notes SET archived = 1, updated_at = ?1 WHERE id = ?2 AND user_id = ?3 AND archived = 0",
                params![now, id, user_id],
            )
            .map_err(|e| format!("archive note: {e}"))?;

        if changed == 0 {
            return Ok((false, Vec::new()));
        }
        let deleted_ids = Self::delete_note_chunks(&tx, id)?;
        tx.commit().map_err(|e| format!("commit forget: {e}"))?;
        Ok((true, deleted_ids))
    }

    pub fn get_note(&self, id: i64, section: Option<&str>) -> Result<Option<NoteDetail>, String> {
        self.get_note_for_user("default", id, section, false)
    }

    pub fn get_note_for_user(
        &self,
        user_id: &str,
        id: i64,
        section: Option<&str>,
        include_source: bool,
    ) -> Result<Option<NoteDetail>, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let row: Option<(i64, String, String, String, String, String, String, String, String)> = conn
            .query_row(
                "SELECT id, title, note_type, tags, markdown, created_at, updated_at, status, source
                 FROM notes WHERE id = ?1 AND user_id = ?2 AND archived = 0",
                params![id, user_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| format!("get note: {e}"))?;

        let Some((
            id,
            title,
            note_type,
            tags_json,
            markdown,
            created_at,
            updated_at,
            status_str,
            source_str,
        )) = row
        else {
            return Ok(None);
        };
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let (sec_name, out_md, has_more) =
            if let Some(sec) = section.map(str::trim).filter(|s| !s.is_empty()) {
                let extracted = extract_section(&markdown, sec)
                    .ok_or_else(|| format!("Section '{sec}' not found in note {id}"))?;
                (sec.to_string(), extracted, false)
            } else {
                extract_first_section(&title, &markdown)
            };

        let (status_out, superseded_by) = if status_str == "deprecated" {
            let rep: Option<i64> = conn
                .query_row(
                    "SELECT id FROM notes WHERE supersedes_id = ?1 AND user_id = ?2 AND archived = 0 ORDER BY id DESC LIMIT 1",
                    params![id, user_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| format!("lookup replacement: {e}"))?;
            (Some("deprecated".to_string()), rep)
        } else {
            (None, None)
        };

        Ok(Some(NoteDetail {
            id,
            title,
            note_type,
            tags,
            section: sec_name,
            markdown: out_md,
            truncated: has_more,
            status: status_out,
            superseded_by,
            source: if include_source {
                Some(source_str)
            } else {
                None
            },
            created_at,
            updated_at,
        }))
    }

    pub fn recent_notes(&self, limit: usize) -> Result<Vec<NoteSummary>, String> {
        self.recent_notes_for_user("default", limit)
    }

    pub fn recent_notes_for_user(
        &self,
        user_id: &str,
        limit: usize,
    ) -> Result<Vec<NoteSummary>, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, note_type, tags, updated_at
                 FROM notes
                 WHERE user_id = ?1 AND archived = 0 AND status != 'deprecated'
                   AND (valid_to IS NULL OR valid_to > ?2)
                 ORDER BY updated_at DESC, id DESC
                 LIMIT ?3",
            )
            .map_err(|e| format!("prep recent: {e}"))?;

        let rows = stmt
            .query_map(params![user_id, now, limit as i64], |r| {
                let tags_json: String = r.get(3)?;
                let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
                Ok(NoteSummary {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    note_type: r.get(2)?,
                    tags,
                    updated_at: r.get(4)?,
                })
            })
            .map_err(|e| format!("query recent: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("collect recent: {e}"))?;
        Ok(rows)
    }

    pub fn history_count(&self, note_id: i64) -> Result<i64, String> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        conn.query_row(
            "SELECT COUNT(*) FROM note_history WHERE note_id = ?1",
            [note_id],
            |r| r.get(0),
        )
        .map_err(|e| format!("history count: {e}"))
    }

    pub fn search_candidates(
        &self,
        raw_query: &str,
        query_vec: &[f32],
        k_per_leg: usize,
    ) -> Result<Vec<SearchCandidate>, String> {
        self.search_candidates_mode(raw_query, Some(query_vec), k_per_leg, true)
    }

    pub fn search_candidates_mode(
        &self,
        raw_query: &str,
        query_vec: Option<&[f32]>,
        k_per_leg: usize,
        use_fts: bool,
    ) -> Result<Vec<SearchCandidate>, String> {
        self.search_candidates_for_user("default", raw_query, query_vec, None, k_per_leg, use_fts)
    }

    pub fn search_candidates_for_user(
        &self,
        user_id: &str,
        raw_query: &str,
        query_vec: Option<&[f32]>,
        qdrant_hits: Option<&[(i64, f32)]>,
        k_per_leg: usize,
        use_fts: bool,
    ) -> Result<Vec<SearchCandidate>, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self
            .conn
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let mut map: HashMap<i64, SearchCandidate> = HashMap::new();

        if use_fts && let Some(fts_query) = escape_fts5_query(raw_query) {
            let mut stmt = conn
                .prepare(
                    "SELECT c.id, c.note_id, n.title, n.note_type, n.status, c.section, c.summary, c.content, c.token_count, bm25(chunks_fts) AS rank
                     FROM chunks_fts
                     JOIN chunks c ON c.id = chunks_fts.rowid
                     JOIN notes n ON n.id = c.note_id
                     WHERE chunks_fts MATCH ?1 AND n.archived = 0 AND n.status != 'deprecated'
                       AND (n.valid_to IS NULL OR n.valid_to > ?2) AND n.user_id = ?3
                     ORDER BY rank
                     LIMIT ?4",
                )
                .map_err(|e| format!("prep fts search: {e}"))?;

            let rows = stmt
                .query_map(params![fts_query, now, user_id, k_per_leg as i64], |r| {
                    let tc: i64 = r.get(8)?;
                    Ok(SearchCandidate {
                        chunk_id: r.get(0)?,
                        note_id: r.get(1)?,
                        title: r.get(2)?,
                        note_type: r.get(3)?,
                        status: r.get(4)?,
                        section: r.get(5)?,
                        summary: r.get(6)?,
                        content: r.get(7)?,
                        token_count: tc.max(0) as usize,
                        fts_rank: Some(r.get(9)?),
                        vec_distance: None,
                        qdrant_score: None,
                    })
                })
                .map_err(|e| format!("run fts search: {e}"))?;

            for row in rows {
                let cand = row.map_err(|e| format!("row fts: {e}"))?;
                map.insert(cand.chunk_id, cand);
            }
        }

        if let Some(qhits) = qdrant_hits {
            let mut stmt = conn
                .prepare(
                    "SELECT c.id, c.note_id, n.title, n.note_type, n.status, c.section, c.summary, c.content, c.token_count
                     FROM chunks c
                     JOIN notes n ON n.id = c.note_id
                     WHERE c.id = ?1 AND n.archived = 0 AND n.status != 'deprecated'
                       AND (n.valid_to IS NULL OR n.valid_to > ?2) AND n.user_id = ?3",
                )
                .map_err(|e| format!("prep qdrant hydrate: {e}"))?;
            for &(cid, score) in qhits {
                let cand_opt = stmt
                    .query_row(params![cid, now, user_id], |r| {
                        let tc: i64 = r.get(8)?;
                        Ok(SearchCandidate {
                            chunk_id: r.get(0)?,
                            note_id: r.get(1)?,
                            title: r.get(2)?,
                            note_type: r.get(3)?,
                            status: r.get(4)?,
                            section: r.get(5)?,
                            summary: r.get(6)?,
                            content: r.get(7)?,
                            token_count: tc.max(0) as usize,
                            fts_rank: None,
                            vec_distance: None,
                            qdrant_score: Some(score),
                        })
                    })
                    .optional()
                    .map_err(|e| format!("qdrant hydrate: {e}"))?;
                if let Some(cand) = cand_opt {
                    map.entry(cand.chunk_id)
                        .and_modify(|existing| existing.qdrant_score = cand.qdrant_score)
                        .or_insert(cand);
                }
            }
        } else if let Some(qvec) = query_vec {
            let mut vec_stmt = conn
                .prepare(
                    "SELECT v.rowid, c.note_id, n.title, n.note_type, n.status, c.section, c.summary, c.content, c.token_count, v.distance
                     FROM chunks_vec v
                     JOIN chunks c ON c.id = v.rowid
                     JOIN notes n ON n.id = c.note_id
                     WHERE v.embedding MATCH ?1 AND k = ?2 AND n.archived = 0 AND n.status != 'deprecated'
                       AND (n.valid_to IS NULL OR n.valid_to > ?3) AND n.user_id = ?4
                     ORDER BY v.distance",
                )
                .map_err(|e| format!("prep vec search: {e}"))?;

            let vec_rows = vec_stmt
                .query_map(
                    params![qvec.as_bytes(), k_per_leg as i64, now, user_id],
                    |r| {
                        let tc: i64 = r.get(8)?;
                        Ok(SearchCandidate {
                            chunk_id: r.get(0)?,
                            note_id: r.get(1)?,
                            title: r.get(2)?,
                            note_type: r.get(3)?,
                            status: r.get(4)?,
                            section: r.get(5)?,
                            summary: r.get(6)?,
                            content: r.get(7)?,
                            token_count: tc.max(0) as usize,
                            fts_rank: None,
                            vec_distance: Some(r.get(9)?),
                            qdrant_score: None,
                        })
                    },
                )
                .map_err(|e| format!("run vec search: {e}"))?;

            for row in vec_rows {
                let cand = row.map_err(|e| format!("row vec: {e}"))?;
                map.entry(cand.chunk_id)
                    .and_modify(|existing| existing.vec_distance = cand.vec_distance)
                    .or_insert(cand);
            }
        }

        Ok(map.into_values().collect())
    }
}

/// Escape arbitrary user input for FTS5 MATCH so symbols, quotes, and operators never error.
pub fn escape_fts5_query(raw: &str) -> Option<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in raw.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            cur.push(ch);
        } else if !cur.is_empty() {
            tokens.push(format!("\"{}\"", cur));
            cur.clear();
        }
    }
    if !cur.is_empty() {
        tokens.push(format!("\"{}\"", cur));
    }
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" OR "))
    }
}

fn extract_section(markdown: &str, target: &str) -> Option<String> {
    let needle = target.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut capturing = false;
    let mut capture_level = 0usize;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            let level = trimmed.chars().take_while(|&c| c == '#').count();
            let heading_text = trimmed[level..].trim().to_ascii_lowercase();
            if capturing && level <= capture_level {
                break;
            }
            if !capturing && heading_text.contains(&needle) {
                capturing = true;
                capture_level = level;
            }
        }
        if capturing {
            out.push(line);
        }
    }

    if out.is_empty() {
        None
    } else {
        Some(out.join("\n"))
    }
}

fn extract_first_section(title: &str, markdown: &str) -> (String, String, bool) {
    let mut sec_name = title.trim().to_string();
    let mut out = Vec::new();
    let mut seen_heading = false;
    let mut has_more = false;

    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') && trimmed.chars().take_while(|&c| c == '#').count() <= 6 {
            let heading = trimmed.trim_start_matches('#').trim();
            if !heading.is_empty() {
                if !seen_heading && out.is_empty() {
                    seen_heading = true;
                    sec_name = heading.to_string();
                } else {
                    has_more = true;
                    break;
                }
            }
        }
        out.push(line);
    }

    (sec_name, out.join("\n"), has_more)
}
