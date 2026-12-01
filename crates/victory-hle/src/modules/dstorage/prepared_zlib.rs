//! Optional immutable replay cache for the normal zlib-only file request.
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{Files, Io};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_SHARE_READ, GetFileInformationByHandle,
};

const MAGIC: &str = "VICTORY_DSTORAGE_PREPARED_ZLIB_V1";
const MAX_INDEX: u64 = 16 << 20;
static LOOKUPS: AtomicU64 = AtomicU64::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct FileIdentity {
    volume: u32,
    id: u64,
    bytes: u64,
    written: u64,
}

impl FileIdentity {
    pub(super) fn of(file: &File) -> Option<Self> {
        path()?;
        Self::read(file)
    }

    fn read(file: &File) -> Option<Self> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The file is our open read-only handle.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) } == 0 {
            return None;
        }
        Some(Self {
            volume: info.dwVolumeSerialNumber,
            id: wide(info.nFileIndexHigh, info.nFileIndexLow),
            bytes: wide(info.nFileSizeHigh, info.nFileSizeLow),
            written: wide(info.ftLastWriteTime.dwHighDateTime, info.ftLastWriteTime.dwLowDateTime),
        })
    }
}

fn wide(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct RequestKey {
    source: FileIdentity,
    offset: u64,
    compressed: u32,
    capacity: u32,
}

#[derive(Clone, Copy)]
struct Entry {
    offset: u64,
    bytes: u32,
    crc: u32,
}

struct Cache {
    pack: Files,
    entries: HashMap<RequestKey, Entry>,
}

fn path() -> Option<&'static Path> {
    static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("VICTORY_DSTORAGE_PREPARED_ZLIB")
        .filter(|s| !s.is_empty()).map(PathBuf::from)).as_deref()
}

fn open_read(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid prepared zlib index")
}

impl Cache {
    fn open(path: &Path) -> io::Result<Self> {
        let pack = open_read(path)?;
        let size = pack.metadata()?.len();
        let mut index_name = OsString::from(path.as_os_str());
        index_name.push(".idx");
        let mut index = String::new();
        open_read(Path::new(&index_name))?.take(MAX_INDEX + 1).read_to_string(&mut index)?;
        if index.len() as u64 > MAX_INDEX {
            return Err(invalid());
        }
        let expected = std::env::var("VICTORY_DSTORAGE_PREPARED_INDEX_CRC32")
            .ok().and_then(|v| v.parse().ok()).ok_or_else(invalid)?;
        let entries = checked_parse(&index, size, expected).ok_or_else(invalid)?;
        Ok(Self { pack: Files::new(pack, Io::Handles), entries })
    }

    fn read(&self, entry: Entry) -> Option<Vec<u8>> {
        let mut bytes = vec![0u8; entry.bytes as usize];
        let mut done = 0;
        while done < bytes.len() {
            let count = self.pack.read_at(&mut bytes[done..], entry.offset + done as u64).ok()?;
            if count == 0 {
                return None;
            }
            done += count;
        }
        (zlib_rs::crc32::crc32(0, &bytes) == entry.crc).then_some(bytes)
    }
}

fn checked_parse(index: &str, pack_size: u64, expected: u32) -> Option<HashMap<RequestKey, Entry>> {
    if zlib_rs::crc32::crc32(0, index.as_bytes()) != expected {
        return None;
    }
    parse(index, pack_size)
}

fn parse(index: &str, pack_size: u64) -> Option<HashMap<RequestKey, Entry>> {
    let mut lines = index.lines();
    let (magic, size) = lines.next()?.split_once('\t')?;
    if magic != MAGIC || size.parse::<u64>().ok()? != pack_size {
        return None;
    }
    let mut entries = HashMap::new();
    for line in lines {
        let mut fields = line.split('\t');
        let mut numbers = [0u64; 10];
        for value in &mut numbers {
            *value = fields.next()?.parse().ok()?;
        }
        if fields.next().is_some() {
            return None;
        }
        let [volume, id, bytes, written, offset, compressed, capacity, at, decoded, crc] = numbers;
        if offset.checked_add(compressed)? > bytes || !matches!(at.checked_add(decoded), Some(end) if end <= pack_size)
            || decoded > capacity
        {
            return None;
        }
        // The stock SIMD decoder may touch the unused tail of a short output.
        if decoded != capacity {
            continue;
        }
        let source = FileIdentity { volume: volume.try_into().ok()?, id, bytes, written };
        let key = RequestKey { source, offset, compressed: compressed.try_into().ok()?, capacity: capacity.try_into().ok()? };
        let entry = Entry { offset: at, bytes: decoded.try_into().ok()?, crc: crc.try_into().ok()? };
        if entries.insert(key, entry).is_some() {
            return None;
        }
    }
    (!entries.is_empty()).then_some(entries)
}

pub(super) fn read(source: FileIdentity, offset: u64, compressed: u32, capacity: u32) -> Option<Vec<u8>> {
    static CACHE: OnceLock<Option<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        let path = path()?;
        match Cache::open(path) {
            Ok(cache) => {
                tracing::info!(entries = cache.entries.len(), "dstorage: prepared zlib cache ready");
                Some(cache)
            }
            Err(error) => {
                tracing::warn!(%error, "dstorage: could not open prepared zlib cache");
                None
            }
        }
    }).as_ref()?;
    let n = LOOKUPS.fetch_add(1, Relaxed) + 1;
    let bytes = cache.entries.get(&RequestKey { source, offset, compressed, capacity })
        .and_then(|&entry| match cache.read(entry) {
            Some(bytes) => {
                HITS.fetch_add(1, Relaxed);
                Some(bytes)
            }
            None => {
                FAILED.fetch_add(1, Relaxed);
                None
            }
        });
    if n == 1 || n.is_multiple_of(128) {
        tracing::info!(lookups = n, valid_payloads = HITS.load(Relaxed), invalid = FAILED.load(Relaxed),
            "dstorage: prepared zlib lookups");
    }
    bytes
}

pub(super) fn verify() -> bool {
    static VERIFY: OnceLock<bool> = OnceLock::new();
    *VERIFY.get_or_init(|| std::env::var_os("VICTORY_DSTORAGE_PREPARED_VERIFY").is_some_and(|v| v == "1"))
}

pub(super) fn served(bytes: usize) {
    static REQUESTS: AtomicU64 = AtomicU64::new(0);
    static BYTES: AtomicU64 = AtomicU64::new(0);
    BYTES.fetch_add(bytes as u64, Relaxed);
    let count = REQUESTS.fetch_add(1, Relaxed) + 1;
    if count == 1 || count.is_multiple_of(128) {
        tracing::info!(count, bytes = BYTES.load(Relaxed), "dstorage: prepared zlib delivered");
    }
}

pub(super) fn verified() {
    static VERIFIED: AtomicU64 = AtomicU64::new(0);
    let count = VERIFIED.fetch_add(1, Relaxed) + 1;
    if count == 1 || count.is_multiple_of(128) {
        tracing::info!(count, "dstorage: prepared zlib outputs matched stock inflate");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_rejects_truncation_bad_keys_and_overlapping_identity() {
        let good = format!("{MAGIC}\t8\n1\t2\t16\t4\t6\t2\t3\t3\t3\t0\n");
        let crc = zlib_rs::crc32::crc32(0, good.as_bytes());
        let entries = checked_parse(&good, 8, crc).unwrap();
        assert!(checked_parse(&good.replace("6\t2\t3", "7\t2\t3"), 8, crc).is_none());
        assert!(parse(&good.replace("6\t2\t3\t", "6\t2\t5\t"), 8).is_none());
        let key = *entries.keys().next().unwrap();
        assert_eq!(key.source.written, 4);
        assert_eq!(entries[&key].bytes, 3);
        assert!(parse(&good, 7).is_none());
        assert!(parse(&good.replace("3\t3\t0", "7\t3\t0"), 8).is_none());
        assert!(parse(&good.replace("3\t3\t0", "1\t6\t0"), 8).is_none());
        assert!(parse(&good.replace("6\t2\t3", "15\t2\t3"), 8).is_none());
        assert!(parse(&(good + "1\t2\t16\t4\t6\t2\t3\t3\t3\t0\n"), 8).is_none());
    }

    #[test]
    fn exact_record_reads_and_corruption_miss() {
        let name = std::env::temp_dir().join(format!("victory-prepared-test-{}.bin", std::process::id()));
        std::fs::write(&name, b"000abc--").unwrap();
        let file = open_read(&name).unwrap();
        let identity = FileIdentity::read(&file).unwrap();
        assert_eq!(identity.bytes, 8);
        let cache = Cache { pack: Files::new(file, Io::Handles), entries: HashMap::new() };
        let crc = zlib_rs::crc32::crc32(0, b"abc");
        assert_eq!(cache.read(Entry { offset: 3, bytes: 3, crc }).unwrap(), b"abc");
        assert!(cache.read(Entry { offset: 4, bytes: 3, crc }).is_none());
        assert!(cache.read(Entry { offset: 7, bytes: 3, crc }).is_none());
        drop(cache);
        std::fs::remove_file(name).unwrap();
    }
}


