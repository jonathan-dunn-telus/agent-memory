use crate::adapters::{SessionMeta, Turn};
use crate::util::{chmod_private, db_path, hash_str, now_s, secure_db_files};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::path::Path;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS files(
  path TEXT PRIMARY KEY,
  adapter TEXT NOT NULL,
  mtime_ns INTEGER NOT NULL,
  size INTEGER NOT NULL,
  sessions INTEGER NOT NULL DEFAULT 0,
  turns INTEGER NOT NULL DEFAULT 0,
  ingested_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions(
  key TEXT PRIMARY KEY,
  sid TEXT UNIQUE,
  harness TEXT NOT NULL,
  native_id TEXT,
  path TEXT,
  cwd TEXT,
  title TEXT,
  model TEXT,
  started_at INTEGER,
  ended_at INTEGER,
  turns INTEGER NOT NULL DEFAULT 0,
  deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS sessions_harness ON sessions(harness);
CREATE INDEX IF NOT EXISTS sessions_time ON sessions(ended_at DESC);
CREATE TABLE IF NOT EXISTS turns(
  id INTEGER PRIMARY KEY,
  session_key TEXT NOT NULL,
  uid TEXT NOT NULL,
  seq INTEGER NOT NULL,
  role TEXT NOT NULL,
  at INTEGER,
  body TEXT NOT NULL DEFAULT '',
  thinking TEXT NOT NULL DEFAULT '',
  tools TEXT NOT NULL DEFAULT '',
  UNIQUE(session_key, uid)
);
CREATE INDEX IF NOT EXISTS turns_session_seq ON turns(session_key, seq);
CREATE INDEX IF NOT EXISTS turns_at ON turns(at);
"#;

const FTS_TABLE: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS turns_fts USING fts5(
  body, thinking, tools,
  content='turns', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2'
);
"#;

const FTS_TRIGGERS: &str = r#"
CREATE TRIGGER IF NOT EXISTS turns_ai AFTER INSERT ON turns BEGIN
  INSERT INTO turns_fts(rowid, body, thinking, tools)
  VALUES (new.id, new.body, new.thinking, new.tools);
END;
CREATE TRIGGER IF NOT EXISTS turns_ad AFTER DELETE ON turns BEGIN
  INSERT INTO turns_fts(turns_fts, rowid, body, thinking, tools)
  VALUES ('delete', old.id, old.body, old.thinking, old.tools);
END;
CREATE TRIGGER IF NOT EXISTS turns_au AFTER UPDATE ON turns BEGIN
  INSERT INTO turns_fts(turns_fts, rowid, body, thinking, tools)
  VALUES ('delete', old.id, old.body, old.thinking, old.tools);
  INSERT INTO turns_fts(rowid, body, thinking, tools)
  VALUES (new.id, new.body, new.thinking, new.tools);
END;
"#;

pub struct Database {
    pub conn: Connection,
}

impl Database {
    pub fn open(home: &Path) -> Result<Self> {
        let path = db_path(home);
        let conn = Connection::open(&path).with_context(|| format!("open {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        chmod_private(&path, 0o600);
        Ok(Self { conn })
    }

    pub fn open_read(home: &Path) -> Result<Self> {
        let path = db_path(home);
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("open {}", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "query_only", true)?;
        Ok(Self { conn })
    }

    pub fn init(&mut self, full: bool) -> Result<()> {
        self.conn.pragma_update(None, "journal_mode", "WAL")?;
        self.conn.pragma_update(None, "synchronous", "NORMAL")?;
        self.conn.pragma_update(None, "cache_size", -200_000i64)?;
        if full {
            self.conn.execute_batch(
                "DROP TRIGGER IF EXISTS turns_ai;
                 DROP TRIGGER IF EXISTS turns_ad;
                 DROP TRIGGER IF EXISTS turns_au;
                 DROP TABLE IF EXISTS turns_fts;
                 DROP TABLE IF EXISTS turns;
                 DROP TABLE IF EXISTS sessions;
                 DROP TABLE IF EXISTS files;",
            )?;
        }
        self.conn.execute_batch(SCHEMA)?;
        self.conn
            .execute_batch(FTS_TABLE)
            .context("SQLite FTS5 is required; this build of libsqlite3 does not include it")?;
        if !full {
            self.conn.execute_batch(FTS_TRIGGERS)?;
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO meta(key,value) VALUES('schema_version','1')",
            [],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO meta(key,value) VALUES('last_ingest','0')",
            [],
        )?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn file_state(&self, path: &str) -> Result<Option<(i64, i64)>> {
        self.conn
            .query_row(
                "SELECT mtime_ns, size FROM files WHERE path=?1",
                [path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn record_file(
        &self,
        path: &str,
        adapter: &str,
        mtime_ns: i64,
        size: i64,
        sessions: i64,
        turns: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO files(path,adapter,mtime_ns,size,sessions,turns,ingested_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![path, adapter, mtime_ns, size, sessions, turns, now_s()],
        )?;
        Ok(())
    }

    pub fn upsert_session(
        &self,
        key: &str,
        path: &str,
        adapter: &str,
        meta: &SessionMeta,
    ) -> Result<String> {
        let native = meta.native_id.as_deref().unwrap_or(key);
        let base = format!("{adapter}:{native}");
        if let Some(sid) = self
            .conn
            .query_row("SELECT sid FROM sessions WHERE key=?1", [key], |row| {
                row.get::<_, String>(0)
            })
            .optional()?
        {
            self.conn.execute(
                "UPDATE sessions SET harness=?1, native_id=?2, path=?3, cwd=?4, title=?5,
                 model=?6, started_at=?7, ended_at=?8, deleted=0 WHERE key=?9",
                params![
                    adapter,
                    native,
                    path,
                    meta.cwd,
                    meta.title,
                    meta.model,
                    meta.started_at,
                    meta.ended_at,
                    key
                ],
            )?;
            return Ok(sid);
        }

        let mut sid = base;
        if self
            .conn
            .query_row("SELECT 1 FROM sessions WHERE sid=?1", [&sid], |_| Ok(()))
            .optional()?
            .is_some()
        {
            sid = format!("{sid}#{}", hash_str(key));
        }
        self.conn.execute(
            "INSERT INTO sessions(key,sid,harness,native_id,path,cwd,title,model,started_at,ended_at,turns)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0)",
            params![
                key,
                sid,
                adapter,
                native,
                path,
                meta.cwd,
                meta.title,
                meta.model,
                meta.started_at,
                meta.ended_at
            ],
        )?;
        Ok(sid)
    }

    pub fn session_exists(&self, key: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM sessions WHERE key=?1", [key], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn insert_turns(&mut self, key: &str, turns: &[Turn]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut inserted = 0usize;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO turns(session_key,uid,seq,role,at,body,thinking,tools)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            )?;
            for turn in turns {
                let changed = stmt.execute(params![
                    key,
                    turn.uid,
                    turn.seq,
                    turn.role,
                    turn.at,
                    turn.body,
                    turn.thinking,
                    turn.tools
                ])?;
                inserted += changed;
            }
        }
        tx.execute(
            "UPDATE sessions SET turns=(SELECT COUNT(*) FROM turns WHERE session_key=?1),
             started_at=COALESCE(started_at,(SELECT MIN(at) FROM turns WHERE session_key=?1)),
             ended_at=COALESCE(ended_at,(SELECT MAX(at) FROM turns WHERE session_key=?1))
             WHERE key=?1",
            [key],
        )?;
        tx.commit()?;
        Ok(inserted)
    }

    pub fn rebuild_fts(&self) -> Result<()> {
        self.conn
            .execute_batch("INSERT INTO turns_fts(turns_fts) VALUES('rebuild');")?;
        self.conn.execute_batch(FTS_TRIGGERS)?;
        Ok(())
    }

    pub fn session_turns(&self, key: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM turns WHERE session_key=?1",
            [key],
            |row| row.get(0),
        )?)
    }
}

pub fn secure(home: &Path) {
    secure_db_files(home);
}
