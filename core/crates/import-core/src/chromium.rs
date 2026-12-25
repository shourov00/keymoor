//! Reads an Electron app's IndexedDB from its files, so it works while the app runs and holds the lock.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

const LOG_BLOCK: usize = 32 * 1024;
const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const MAX_UNPACKED: usize = 256 << 20;
const MAX_DEPTH: usize = 64;

#[derive(Default)]
pub(crate) struct Databases {
    pub stores: HashMap<String, Vec<Map<String, Value>>>,
    pub damaged: usize,
}

/// The files of one database, by name.
pub type Files = BTreeMap<String, Vec<u8>>;

/// Reads the files that belong to the present state of a database.
pub fn database_files(folder: &Path) -> Result<Files> {
    // The app may replace files between reading the list of files and the files themselves.
    let mut tries = 0;
    loop {
        match files_once(folder) {
            Err(e) if e.kind() == ErrorKind::NotFound && tries < 3 && folder.join("CURRENT").exists() => tries += 1,
            r => return r,
        }
    }
}

fn manifest_name(current: &[u8]) -> Result<String> {
    let name = String::from_utf8_lossy(current).trim().to_owned();
    if !name.starts_with("MANIFEST-") || name.contains(['/', '\\']) {
        return Err(Error::new(ErrorKind::InvalidData, "not a database"));
    }
    Ok(name)
}
fn is_log(name: &str, first: u64) -> bool {
    name.strip_suffix(".log").and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n >= first)
}

fn files_once(folder: &Path) -> Result<Files> {
    let mut all = Files::new();
    let current = std::fs::read(folder.join("CURRENT"))?;
    let name = manifest_name(&current)?;
    let manifest = std::fs::read(folder.join(&name))?;
    let live = live_files(&manifest);
    all.extend([("CURRENT".to_owned(), current), (name, manifest)]);
    for number in live.tables {
        let read = |ext| std::fs::read(folder.join(format!("{number:06}.{ext}")));
        all.insert(format!("{number:06}.ldb"), read("ldb").or_else(|_| read("sst"))?);
    }
    for file in std::fs::read_dir(folder)? {
        let name = file?.file_name().to_string_lossy().into_owned();
        if is_log(&name, live.first_log) {
            let log = std::fs::read(folder.join(&name))?;
            all.insert(name, log);
        }
    }
    Ok(all)
}

pub(crate) fn read(files: &Files, key_path: &str) -> Result<Databases> {
    let file = |name: &str| files.get(name).ok_or_else(|| Error::new(ErrorKind::NotFound, format!("{name} is missing")));
    let live = live_files(file(&manifest_name(file("CURRENT")?)?)?);
    let mut out = Databases::default();
    let mut entries = Entries::default();
    for number in live.tables {
        out.damaged += read_table(file(&format!("{number:06}.ldb"))?, &mut entries).is_none() as usize;
    }
    for (_, log) in files.iter().filter(|(name, _)| is_log(name, live.first_log)) {
        for batch in log_records(log) {
            read_batch(&batch, &mut entries);
        }
    }
    collect(entries, key_path, &mut out);
    Ok(out)
}

/// The newest version of each key; `None` for deleted ones.
#[derive(Default)]
struct Entries(HashMap<Vec<u8>, (u64, Option<Vec<u8>>)>);

impl Entries {
    fn add(&mut self, key: &[u8], sequence: u64, value: Option<&[u8]>) {
        if self.0.get(key).is_none_or(|(s, _)| *s <= sequence) {
            self.0.insert(key.to_vec(), (sequence, value.map(<[u8]>::to_vec)));
        }
    }
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn little_endian(&mut self, n: usize) -> Option<u64> {
        Some(self.take(n)?.iter().rev().fold(0, |a, b| a << 8 | *b as u64))
    }
    fn varint(&mut self) -> Option<u64> {
        let mut out = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            out |= ((b & 0x7f) as u64) << shift;
            if b < 0x80 {
                return Some(out);
            }
        }
        None
    }
    fn double(&mut self) -> Option<Value> {
        let n = f64::from_bits(self.little_endian(8)?);
        Some(if n.fract() == 0.0 && n.abs() < 9e15 { Value::from(n as i64) } else { Value::from(n) })
    }
    fn size(&mut self) -> Option<usize> {
        self.varint()?.try_into().ok()
    }
    fn sized(&mut self) -> Option<&'a [u8]> {
        let n = self.size()?;
        self.take(n)
    }
}

#[derive(Default)]
struct Live {
    tables: BTreeSet<u64>,
    first_log: u64,
}

fn live_files(manifest: &[u8]) -> Live {
    fn edit(record: &[u8], live: &mut Live) -> Option<()> {
        let mut c = Cursor(record);
        while !c.0.is_empty() {
            match c.varint()? {
                1 => drop(c.sized()?),
                2 => live.first_log = c.varint()?,
                3 | 4 | 9 => drop(c.varint()?),
                5 => {
                    c.varint()?;
                    c.sized()?;
                }
                6 => {
                    c.varint()?;
                    live.tables.remove(&c.varint()?);
                }
                7 => {
                    c.varint()?;
                    live.tables.insert(c.varint()?);
                    c.varint()?;
                    c.sized()?;
                    c.sized()?;
                }
                _ => return None,
            }
        }
        Some(())
    }
    let mut live = Live::default();
    for record in log_records(manifest) {
        edit(&record, &mut live);
    }
    live
}

/// Ends quietly at a record that is only half written.
fn log_records(file: &[u8]) -> Vec<Vec<u8>> {
    fn next<'a>(c: &mut Cursor<'a>) -> Option<(u8, &'a [u8])> {
        c.take(4)?;
        let n = c.little_endian(2)? as usize;
        Some((c.byte()?, c.take(n)?))
    }
    let (mut out, mut part) = (vec![], vec![]);
    for block in file.chunks(LOG_BLOCK) {
        let mut c = Cursor(block);
        while let Some((kind, body)) = next(&mut c) {
            match kind {
                1 => out.push(body.to_vec()),
                2 => part = body.to_vec(),
                3 => part.extend(body),
                4 => {
                    part.extend(body);
                    out.push(std::mem::take(&mut part));
                }
                _ => break,
            }
        }
    }
    out
}

fn read_batch(batch: &[u8], out: &mut Entries) -> Option<()> {
    let mut c = Cursor(batch);
    let first = c.little_endian(8)?;
    for i in 0..c.little_endian(4)? {
        let kind = c.byte()?;
        let key = c.sized()?;
        let value = if kind == 1 { Some(c.sized()?) } else { None };
        out.add(key, first.wrapping_add(i), value);
    }
    Some(())
}

fn read_table(file: &[u8], out: &mut Entries) -> Option<()> {
    let mut footer = Cursor(file.get(file.len().checked_sub(48)?..)?);
    if u64::from_le_bytes(footer.0[40..].try_into().ok()?) != TABLE_MAGIC {
        return None;
    }
    footer.varint()?;
    footer.varint()?;
    let index = block(file, &mut footer)?;
    let mut complete = Some(());
    each_entry(&index, |_, handle| {
        let read = block(file, &mut Cursor(handle)).and_then(|b| {
            each_entry(&b, |key, value| {
                let (key, tail) = key.split_at_checked(key.len().checked_sub(8)?)?;
                let tail = u64::from_le_bytes(tail.try_into().ok()?);
                out.add(key, tail >> 8, (tail & 0xff == 1).then_some(value));
                Some(())
            })
        });
        if read.is_none() {
            complete = None;
        }
        Some(())
    })?;
    complete
}

fn block(file: &[u8], handle: &mut Cursor) -> Option<Vec<u8>> {
    let (offset, size) = (handle.size()?, handle.size()?);
    let end = offset.checked_add(size)?;
    let data = file.get(offset..end)?;
    match file.get(end)? {
        0 => Some(data.to_vec()),
        1 => unpack(data),
        _ => None,
    }
}

fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    if snap::raw::decompress_len(data).ok()? > MAX_UNPACKED {
        return None;
    }
    snap::raw::Decoder::new().decompress_vec(data).ok()
}

fn each_entry(block: &[u8], mut f: impl FnMut(&[u8], &[u8]) -> Option<()>) -> Option<()> {
    let (body, count) = block.split_last_chunk::<4>()?;
    let restarts = (u32::from_le_bytes(*count) as usize).checked_mul(4)?;
    let mut c = Cursor(body.get(..body.len().checked_sub(restarts)?)?);
    let mut key = vec![];
    while !c.0.is_empty() {
        let (shared, own, value) = (c.size()?, c.size()?, c.size()?);
        if shared > key.len() {
            return None;
        }
        key.truncate(shared);
        key.extend(c.take(own)?);
        f(&key, c.take(value)?)?;
    }
    Some(())
}

fn collect(entries: Entries, key_path: &str, out: &mut Databases) {
    let mut names = HashMap::new();
    let mut records = vec![];
    for (key, (_, value)) in entries.0 {
        let Some(value) = value else { continue };
        match place(&key) {
            Some(Place::StoreName(id)) => {
                let units: Vec<u16> = value.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
                names.insert(id, String::from_utf16_lossy(&units));
            }
            Some(Place::Record(id, number)) => records.push((id, number, value)),
            None => {}
        }
    }
    for (id, number, value) in records {
        let Some(name) = names.get(&id) else { continue };
        match record(&value) {
            Some(Value::Object(mut m)) => {
                // A generated key is not in the record until the app stores that again.
                m.extend(number.map(|n| (key_path.to_owned(), n)));
                out.stores.entry(name.clone()).or_default().push(m);
            }
            Some(_) => {}
            None => out.damaged += 1,
        }
    }
}

type StoreId = (u64, u64);
enum Place {
    StoreName(StoreId),
    Record(StoreId, Option<Value>),
}

fn place(key: &[u8]) -> Option<Place> {
    const STORE_DETAILS: u8 = 50;
    const NAME: u8 = 0;
    let mut c = Cursor(key);
    let sizes = c.byte()? as usize;
    let database = c.little_endian((sizes >> 5) + 1)?;
    let store = c.little_endian((sizes >> 2 & 7) + 1)?;
    let index = c.little_endian((sizes & 3) + 1)?;
    match (database, store, index) {
        (1.., 0, 0) if c.byte()? == STORE_DETAILS => {
            let store = c.varint()?;
            (c.byte()? == NAME).then_some(Place::StoreName((database, store)))
        }
        (1.., 1.., 1) => {
            const NUMBER: u8 = 3;
            let number = (c.byte()? == NUMBER).then(|| c.double()).flatten();
            Some(Place::Record((database, store), number))
        }
        _ => None,
    }
}

fn record(value: &[u8]) -> Option<Value> {
    let mut c = Cursor(value);
    c.varint()?;
    match c.0 {
        [0xff, 0x11, 0x02, packed @ ..] => deserialize(&unpack(packed)?),
        // Kept in a file of its own.
        [0xff, 0x11, 0x01, ..] => None,
        plain => deserialize(plain),
    }
}

/// What `structuredClone` writes: Blink's header, V8's header, one value.
fn deserialize(bytes: &[u8]) -> Option<Value> {
    let mut c = Cursor(bytes);
    while c.0.first() == Some(&0xff) {
        c.byte()?;
        c.varint()?;
        if c.0.first() == Some(&0xfe) {
            c.take(13)?;
        }
    }
    Reader { c, seen: vec![] }.value(0)
}

struct Reader<'a> {
    c: Cursor<'a>,
    seen: Vec<Value>,
}

impl Reader<'_> {
    fn begin(&mut self) -> usize {
        self.seen.push(Value::Null);
        self.seen.len() - 1
    }
    fn end(&mut self, slot: usize, v: Value) -> Value {
        self.seen[slot] = v.clone();
        v
    }
    fn skip_padding(&mut self) {
        while let [0, rest @ ..] = self.c.0 {
            self.c.0 = rest;
        }
    }
    fn at(&mut self, tag: u8) -> bool {
        self.skip_padding();
        let hit = self.c.0.first() == Some(&tag);
        if hit {
            self.c.0 = &self.c.0[1..];
        }
        hit
    }
    fn fields(&mut self, end: u8, depth: usize) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        while !self.at(end) {
            let key = match self.value(depth)? {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            let value = self.value(depth)?;
            out.insert(key, value);
        }
        self.c.varint()?;
        Some(out)
    }
    fn items(&mut self, end: u8, depth: usize) -> Option<Vec<Value>> {
        let mut out = vec![];
        while !self.at(end) {
            out.push(self.value(depth)?);
        }
        self.c.varint()?;
        Some(out)
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        let depth = depth + 1;
        self.skip_padding();
        Some(match self.c.byte()? {
            b'_' | b'0' | b'-' => Value::Null,
            b'T' => true.into(),
            b'F' => false.into(),
            b'I' => {
                let n = self.c.varint()?;
                ((n >> 1) as i64 ^ -((n & 1) as i64)).into()
            }
            b'U' => self.c.varint()?.into(),
            b'N' => self.c.double()?,
            b'Z' => {
                let n = self.c.size()? >> 1;
                self.c.take(n)?;
                Value::Null
            }
            b'"' => self.c.sized()?.iter().map(|b| *b as char).collect::<String>().into(),
            b'c' => {
                let units: Vec<u16> = self.c.sized()?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                String::from_utf16_lossy(&units).into()
            }
            b'S' => String::from_utf8_lossy(self.c.sized()?).into(),
            b'^' => {
                let i = self.c.size()?;
                self.seen.get(i)?.clone()
            }
            b'o' => {
                let slot = self.begin();
                let v = self.fields(b'{', depth)?;
                self.end(slot, v.into())
            }
            b'A' => {
                let slot = self.begin();
                let n = self.c.size()?;
                let mut v = vec![];
                for _ in 0..n {
                    v.push(self.value(depth)?);
                }
                self.fields(b'$', depth)?;
                self.c.varint()?;
                self.end(slot, v.into())
            }
            b'a' => {
                let slot = self.begin();
                self.c.varint()?;
                let v: Vec<_> = self.fields(b'@', depth)?.into_iter().map(|(_, v)| v).collect();
                self.c.varint()?;
                self.end(slot, v.into())
            }
            b';' => {
                let slot = self.begin();
                let v = self.items(b':', depth)?;
                self.end(slot, v.into())
            }
            b'\'' => {
                let slot = self.begin();
                let v = self.items(b',', depth)?;
                self.end(slot, v.into())
            }
            b'D' | b'n' => {
                let slot = self.begin();
                let v = self.c.double()?;
                self.end(slot, v)
            }
            tag @ (b'x' | b'y') => {
                let slot = self.begin();
                self.end(slot, (tag == b'y').into())
            }
            b's' => {
                let slot = self.begin();
                let v = self.value(depth)?;
                self.end(slot, v)
            }
            b'B' => {
                self.begin();
                self.c.sized()?;
                // A view on the buffer, such as Uint8Array, follows it.
                if self.at(b'V') {
                    self.begin();
                    self.c.byte()?;
                    for _ in 0..3 {
                        self.c.varint()?;
                    }
                }
                Value::Null
            }
            _ => return None,
        })
    }
}
