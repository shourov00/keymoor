use crate::{new_id, Db, Entry, Result, Store, StoreError};
use base64::{prelude::BASE64_STANDARD as B64, Engine};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use serde_json::{Map, Value};
use std::io::{Read, Write};
use std::sync::Arc;
use vault_model::{Kind, SessionLog};

/// Uncompressed size of a chunk. Even incompressible data stays below CloudKit's 1 MB per record.
const CHUNK: usize = 256 * 1024;
/// 10 MB of output.
const MAX_CHUNKS: u32 = 40;

fn chunk_id(log: &str, n: u32) -> String {
    format!("{log}:{n:06}")
}
fn pack(data: &[u8]) -> std::io::Result<String> {
    let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
    z.write_all(data)?;
    Ok(B64.encode(z.finish()?))
}

/// Records one session. Nothing is stored before there is output, so a connection that fails
/// leaves no log and does not replace the last good one.
pub struct LogWriter {
    store: Arc<Store>,
    vault: String,
    id: String,
    log: SessionLog,
    /// The last chunk, which is written again until it is full.
    buffer: Vec<u8>,
    saved: usize,
    begun: bool,
    /// Somebody deleted the log while it was being written.
    gone: bool,
}

impl LogWriter {
    pub fn new(store: Arc<Store>, vault: &str, log: SessionLog) -> Self {
        Self { store, vault: vault.into(), id: new_id(), log, buffer: vec![], saved: 0, begun: false, gone: false }
    }

    pub fn has_begun(&self) -> bool {
        self.begun
    }

    /// The log is as large as the largest screen was, so that no line breaks early.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        (self.log.columns, self.log.rows) = (self.log.columns.max(columns), self.log.rows.max(rows));
    }

    pub fn write(&mut self, mut data: &[u8]) -> Result<bool> {
        if self.gone || data.is_empty() {
            return Ok(false);
        }
        let first = !self.begun;
        if first {
            self.store.write(|db| {
                db.conn.execute("INSERT OR IGNORE INTO temp.running VALUES (?1)", [&self.id])?;
                db.put(&self.vault, Kind::SessionLog, &self.id, to_values(&self.log)?)
            })?;
            self.begun = true;
        }
        self.log.byte_count += data.len() as u64;
        while !data.is_empty() {
            let n = data.len().min(CHUNK - self.buffer.len());
            self.buffer.extend_from_slice(&data[..n]);
            data = &data[n..];
            if self.buffer.len() == CHUNK {
                self.save()?;
                self.buffer.clear();
                self.saved = 0;
            }
        }
        Ok(first)
    }

    pub fn save(&mut self) -> Result<()> {
        if self.gone || self.saved == self.buffer.len() {
            return Ok(());
        }
        if self.saved == 0 {
            self.log.chunk_count += 1;
        }
        let n = self.log.chunk_count - 1;
        let old = (self.log.chunk_count - self.log.first_chunk > MAX_CHUNKS).then_some(self.log.first_chunk);
        self.log.first_chunk += old.is_some() as u32;
        let data = pack(&self.buffer).map_err(|_| StoreError::Invalid("compression"))?;
        let kept = self.store.write(|db| {
            if db.item(&self.vault, &self.id)?.is_none_or(|i| i.is_deleted()) {
                return Ok(false);
            }
            if let Some(old) = old {
                db.purge(&self.vault, &chunk_id(&self.id, old))?;
            }
            db.put(&self.vault, Kind::LogChunk, &chunk_id(&self.id, n), Map::from_iter([("data".into(), data.into())]))?;
            db.put(&self.vault, Kind::SessionLog, &self.id, own_values(&self.log)?)?;
            Ok(true)
        })?;
        self.gone = !kept;
        self.saved = self.buffer.len();
        Ok(())
    }

    /// Ends the recording and returns the id of the log, if there is one. Only the latest log of
    /// each host is kept, plus bookmarked ones.
    pub fn finish(mut self, ended_at: i64) -> Result<Option<String>> {
        if !self.begun {
            return Ok(None);
        }
        let saved = self.save();
        self.log.ended_at = ended_at;
        let kept = self.store.write(|db| {
            db.conn.execute("DELETE FROM temp.running WHERE id=?1", [&self.id])?;
            if db.item(&self.vault, &self.id)?.is_none_or(|i| i.is_deleted()) {
                return Ok(false);
            }
            db.put(&self.vault, Kind::SessionLog, &self.id, own_values(&self.log)?)?;
            Ok(true)
        })?;
        saved?;
        if !kept {
            return Ok(None);
        }
        self.store.drop_older_logs(&self.vault, &self.id, &self.log)?;
        Ok(Some(self.id))
    }
}

fn to_values(log: &SessionLog) -> Result<Map<String, Value>> {
    match serde_json::to_value(log)? {
        Value::Object(m) => Ok(m),
        _ => unreachable!("a struct is an object"),
    }
}
/// Without what the user may change while the log is being written.
fn own_values(log: &SessionLog) -> Result<Map<String, Value>> {
    let mut m = to_values(log)?;
    m.remove("bookmarked");
    m.remove("comment");
    Ok(m)
}

impl Store {
    fn drop_older_logs(&self, vault: &str, id: &str, log: &SessionLog) -> Result<()> {
        for old in self.list::<SessionLog>(Some(vault), Kind::SessionLog)? {
            let l = &old.value;
            // Local terminals have no host: each device keeps the latest of its own.
            let same = l.host_id == log.host_id && (l.host_id.is_some() || l.device == log.device);
            if same && old.id != id && !l.bookmarked && l.ended_at != 0 && l.started_at <= log.started_at {
                self.delete(vault, &old.id)?;
            }
        }
        Ok(())
    }

    /// Gives an end to the logs that this device could not finish, because the app was stopped.
    pub fn end_open_logs(&self) -> Result<()> {
        let device = self.device_id();
        for mut e in self.list::<SessionLog>(None, Kind::SessionLog)? {
            if e.value.ended_at != 0 || e.value.device != device {
                continue;
            }
            let last = {
                let db = self.db.lock();
                let running = "SELECT EXISTS(SELECT 1 FROM temp.running WHERE id=?1)";
                if db.conn.query_row(running, [&e.id], |r| r.get::<_, bool>(0))? {
                    continue;
                }
                let id = if e.value.chunk_count > 0 { chunk_id(&e.id, e.value.chunk_count - 1) } else { e.id.clone() };
                db.item(&e.vault_id, &id)?.map_or(0, |i| i.latest_stamp().0 as i64 / 1000)
            };
            e.value.ended_at = last.max(e.value.started_at).max(1);
            self.put_values(&e.vault_id, Kind::SessionLog, &e.id, own_values(&e.value)?)?;
            self.drop_older_logs(&e.vault_id, &e.id, &e.value)?;
        }
        Ok(())
    }

    pub fn delete_logs(&self, vault: &str) -> Result<()> {
        self.list::<SessionLog>(Some(vault), Kind::SessionLog)?.iter().try_for_each(|l| self.delete(vault, &l.id))
    }

    pub fn read_log(&self, vault: &str, id: &str) -> Result<Vec<u8>> {
        let log: SessionLog = self.get(vault, id)?.ok_or(StoreError::NotFound)?;
        let mut out = Vec::with_capacity(log.byte_count.min((MAX_CHUNKS as usize * CHUNK) as u64) as usize);
        for n in log.first_chunk..log.chunk_count {
            // A chunk may still be on its way from another device.
            let Some(body) = self.get::<Value>(vault, &chunk_id(id, n))? else { break };
            let packed = B64
                .decode(body["data"].as_str().unwrap_or_default())
                .map_err(|_| StoreError::Invalid("damaged log"))?;
            DeflateDecoder::new(&packed[..])
                .take(CHUNK as u64)
                .read_to_end(&mut out)
                .map_err(|_| StoreError::Invalid("damaged log"))?;
        }
        Ok(out)
    }

    /// Logs whose text contains `query`, ignoring case and terminal formatting.
    pub fn search_logs(&self, query: &str) -> Result<Vec<Entry<SessionLog>>> {
        let needle = query.to_lowercase();
        let mut out = vec![];
        for log in self.list::<SessionLog>(None, Kind::SessionLog)? {
            let l = &log.value;
            let hit = needle.is_empty()
                || l.title.to_lowercase().contains(&needle)
                || l.comment.to_lowercase().contains(&needle)
                || strip_escapes(&self.read_log(&log.vault_id, &log.id)?).to_lowercase().contains(&needle);
            if hit {
                out.push(log);
            }
        }
        out.sort_by_key(|l| -l.value.started_at);
        Ok(out)
    }
}

pub fn strip_escapes(data: &[u8]) -> String {
    let mut out = Vec::with_capacity(data.len());
    let mut it = data.iter().copied().peekable();
    while let Some(b) = it.next() {
        match b {
            0x1b => match it.next() {
                Some(b'[') => while it.next().is_some_and(|c| !(0x40..=0x7e).contains(&c)) {},
                Some(b']' | b'P' | b'_' | b'^' | b'X') => {
                    while let Some(c) = it.next() {
                        if c == 7 || (c == 0x1b && it.next_if_eq(&b'\\').is_some()) {
                            break;
                        }
                    }
                }
                Some(b'(' | b')' | b'*' | b'+' | b'#' | b'%') => {
                    it.next();
                }
                _ => {}
            },
            8 => {
                out.pop();
            }
            b'\n' | b'\t' | 0x20.. => out.push(b),
            _ => {}
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Db {
    /// Chunks are never edited, so they are removed outright instead of leaving tombstones.
    pub(crate) fn purge_log_chunks(&self, vault: &str, log: &str) -> Result<()> {
        let mut q = self.conn.prepare("SELECT id FROM items WHERE vault_id=?1 AND kind='log_chunk' AND id>=?2 AND id<?3")?;
        let ids: Vec<String> = q
            .query_map([vault, &format!("{log}:"), &format!("{log};")], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        ids.iter().try_for_each(|id| self.purge(vault, id))
    }
}

