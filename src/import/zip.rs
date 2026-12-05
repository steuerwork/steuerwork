//! Reading single files out of a ZIP archive, as OpenDocument files are.
//!
//! Only what an ODS file needs is supported: one archive on one disk,
//! entries stored or compressed with deflate, no encryption and no ZIP64.
//! Everything else is refused rather than half read.
//!
//! The archive comes from an upload, so it is read as hostile. Entries are
//! looked up by name in the central directory and never written anywhere,
//! so a name like `../x` is just a name. A name that appears twice is
//! refused, because readers disagree about which one counts. The number of
//! entries is bounded, and so is the unpacked size of each entry read:
//! inflating stops at the size the directory declares, which must not
//! exceed the caller's cap, and the result must have exactly that size and
//! its CRC-32. Because the cap holds whatever the header says, it also
//! bounds any compression ratio, so a decompression bomb costs at most the
//! cap in memory.
//!
//! An own reader rather than the `zip` crate: reading one known entry
//! takes little code, while the crate brings encryption, writing and half
//! a dozen compression methods that would only widen what an upload can
//! reach (see `docs/upstream.md`).

use std::fmt;

/// Upper bounds for one archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZipLimits {
    /// Entries in the central directory.
    pub max_entries: usize,
}

/// Why an archive or an entry can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// Not a ZIP archive, or one whose structure is broken or truncated,
    /// or an entry that doesn't unpack to what the directory says.
    Damaged,
    /// A ZIP feature this reader leaves out: ZIP64, several disks, or a
    /// compression method other than stored and deflate.
    Unsupported,
    /// An entry encrypted with a password.
    Encrypted,
    /// More entries than [`ZipLimits::max_entries`].
    TooManyEntries { limit: usize },
    /// An entry that unpacks to more than the cap it was read with.
    TooLarge { limit: usize },
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged => write!(f, "damaged ZIP archive"),
            Self::Unsupported => write!(f, "unsupported ZIP feature"),
            Self::Encrypted => write!(f, "encrypted ZIP entry"),
            Self::TooManyEntries { limit } => write!(f, "more than {limit} ZIP entries"),
            Self::TooLarge { limit } => write!(f, "ZIP entry larger than {limit} bytes"),
        }
    }
}

impl std::error::Error for ZipError {}

/// An archive whose central directory has been read.
pub struct Archive<'a> {
    bytes: &'a [u8],
    entries: Vec<Entry<'a>>,
}

/// One entry as the central directory describes it.
struct Entry<'a> {
    name: &'a [u8],
    flags: u16,
    method: u16,
    crc32: u32,
    packed: usize,
    unpacked: usize,
    header: usize,
}

const END_SIGNATURE: u32 = 0x0605_4b50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const DIRECTORY_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const END_LEN: usize = 22;
const DIRECTORY_LEN: usize = 46;
const LOCAL_LEN: usize = 30;
const ENCRYPTED: u16 = 1;
const STRONG_ENCRYPTION: u16 = 1 << 6;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

impl<'a> Archive<'a> {
    /// Reads the central directory of `bytes`.
    pub fn open(bytes: &'a [u8], limits: ZipLimits) -> Result<Self, ZipError> {
        let end = find_end(bytes).ok_or(ZipError::Damaged)?;
        if end >= 20 && u32_at(bytes, end - 20) == Some(ZIP64_LOCATOR_SIGNATURE) {
            return Err(ZipError::Unsupported);
        }
        let field16 = |offset| u16_at(bytes, end + offset).ok_or(ZipError::Damaged);
        let field32 = |offset| u32_at(bytes, end + offset).ok_or(ZipError::Damaged);
        let (disk, directory_disk) = (field16(4)?, field16(6)?);
        let (on_disk, count) = (field16(8)?, field16(10)?);
        let (size, offset) = (field32(12)?, field32(16)?);
        if count == u16::MAX || size == u32::MAX || offset == u32::MAX {
            return Err(ZipError::Unsupported);
        }
        if disk != 0 || directory_disk != 0 || on_disk != count {
            return Err(ZipError::Unsupported);
        }
        let count = usize::from(count);
        if count > limits.max_entries {
            return Err(ZipError::TooManyEntries {
                limit: limits.max_entries,
            });
        }
        let start = to_usize(offset);
        let directory = start
            .checked_add(to_usize(size))
            .filter(|&stop| stop <= end)
            .and_then(|stop| bytes.get(start..stop))
            .ok_or(ZipError::Damaged)?;
        let mut entries: Vec<Entry<'a>> = Vec::with_capacity(count);
        let mut at = 0;
        for _ in 0..count {
            let entry = read_directory_entry(directory, &mut at)?;
            if entries.iter().any(|seen| seen.name == entry.name) {
                return Err(ZipError::Damaged);
            }
            entries.push(entry);
        }
        Ok(Self { bytes, entries })
    }

    /// Whether the archive has an entry of this name.
    pub fn contains(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    /// Unpacks the entry of this name, or gives `None` if there is none.
    /// An entry that would unpack to more than `cap` bytes is refused
    /// without unpacking it.
    pub fn read(&self, name: &str, cap: usize) -> Result<Option<Vec<u8>>, ZipError> {
        let Some(entry) = self.entry(name) else {
            return Ok(None);
        };
        if entry.flags & (ENCRYPTED | STRONG_ENCRYPTION) != 0 {
            return Err(ZipError::Encrypted);
        }
        if entry.unpacked > cap {
            return Err(ZipError::TooLarge { limit: cap });
        }
        let packed = self.packed_data(entry)?;
        let unpacked = match entry.method {
            STORED if entry.packed == entry.unpacked => packed.to_vec(),
            STORED => return Err(ZipError::Damaged),
            DEFLATED => {
                // Stops with an error once the declared size is reached
                // and more data follows, so a lying header costs no more.
                miniz_oxide::inflate::decompress_to_vec_with_limit(packed, entry.unpacked)
                    .map_err(|_| ZipError::Damaged)?
            }
            _ => return Err(ZipError::Unsupported),
        };
        if unpacked.len() != entry.unpacked || crc32(&unpacked) != entry.crc32 {
            return Err(ZipError::Damaged);
        }
        Ok(Some(unpacked))
    }

    fn entry(&self, name: &str) -> Option<&Entry<'a>> {
        self.entries
            .iter()
            .find(|entry| entry.name == name.as_bytes())
    }

    /// The packed bytes of an entry, found through its local header,
    /// which must name the same file.
    fn packed_data(&self, entry: &Entry<'a>) -> Result<&'a [u8], ZipError> {
        let bytes = self.bytes;
        let at = entry.header;
        if u32_at(bytes, at) != Some(LOCAL_SIGNATURE) {
            return Err(ZipError::Damaged);
        }
        let name_len = usize::from(u16_at(bytes, at + 26).ok_or(ZipError::Damaged)?);
        let extra_len = usize::from(u16_at(bytes, at + 28).ok_or(ZipError::Damaged)?);
        let name_start = at + LOCAL_LEN;
        if bytes.get(name_start..name_start + name_len) != Some(entry.name) {
            return Err(ZipError::Damaged);
        }
        let data = name_start + name_len + extra_len;
        data.checked_add(entry.packed)
            .and_then(|stop| bytes.get(data..stop))
            .ok_or(ZipError::Damaged)
    }
}

/// The offset of the end of central directory record: the last place
/// where its signature is followed by exactly its comment.
fn find_end(bytes: &[u8]) -> Option<usize> {
    let last = bytes.len().checked_sub(END_LEN)?;
    let first = last.saturating_sub(usize::from(u16::MAX));
    (first..=last).rev().find(|&at| {
        u32_at(bytes, at) == Some(END_SIGNATURE)
            && u16_at(bytes, at + 20)
                .is_some_and(|comment| at + END_LEN + usize::from(comment) == bytes.len())
    })
}

fn read_directory_entry<'a>(directory: &'a [u8], at: &mut usize) -> Result<Entry<'a>, ZipError> {
    let start = *at;
    if u32_at(directory, start) != Some(DIRECTORY_SIGNATURE) {
        return Err(ZipError::Damaged);
    }
    let field16 = |offset| u16_at(directory, start + offset).ok_or(ZipError::Damaged);
    let field32 = |offset| u32_at(directory, start + offset).ok_or(ZipError::Damaged);
    let (packed, unpacked, header) = (field32(20)?, field32(24)?, field32(42)?);
    if [packed, unpacked, header].contains(&u32::MAX) || field16(34)? != 0 {
        return Err(ZipError::Unsupported);
    }
    let name_len = usize::from(field16(28)?);
    let rest = name_len + usize::from(field16(30)?) + usize::from(field16(32)?);
    let name_start = start + DIRECTORY_LEN;
    let name = directory
        .get(name_start..name_start + name_len)
        .ok_or(ZipError::Damaged)?;
    *at = name_start + rest;
    if *at > directory.len() {
        return Err(ZipError::Damaged);
    }
    Ok(Entry {
        name,
        flags: field16(8)?,
        method: field16(10)?,
        crc32: field32(16)?,
        packed: to_usize(packed),
        unpacked: to_usize(unpacked),
        header: to_usize(header),
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([field[0], field[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn to_usize(value: u32) -> usize {
    // usize has at least 32 bits on every target this builds for.
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// CRC-32 as ZIP uses it (IEEE 802.3, reflected, polynomial 0xEDB88320).
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = if value & 1 == 1 {
                    (value >> 1) ^ 0xEDB8_8320
                } else {
                    value >> 1
                };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |crc, &byte| {
        TABLE[usize::from((crc as u8) ^ byte)] ^ (crc >> 8)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const LIMITS: ZipLimits = ZipLimits { max_entries: 10 };

    /// One file for [`build`].
    pub(crate) struct File<'a> {
        pub name: &'a str,
        pub data: &'a [u8],
        pub deflate: bool,
    }

    /// Writes a ZIP archive the way ordinary tools do, with the sizes and
    /// CRC in both headers.
    pub(crate) fn build(files: &[File<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut directory = Vec::new();
        for file in files {
            let (method, packed) = if file.deflate {
                (
                    DEFLATED,
                    miniz_oxide::deflate::compress_to_vec(file.data, 6),
                )
            } else {
                (STORED, file.data.to_vec())
            };
            let header = out.len() as u32;
            let common = |buffer: &mut Vec<u8>| {
                buffer.extend(20u16.to_le_bytes()); // version needed
                buffer.extend(0u16.to_le_bytes()); // flags
                buffer.extend(method.to_le_bytes());
                buffer.extend(0u32.to_le_bytes()); // time and date
                buffer.extend(crc32(file.data).to_le_bytes());
                buffer.extend((packed.len() as u32).to_le_bytes());
                buffer.extend((file.data.len() as u32).to_le_bytes());
                buffer.extend((file.name.len() as u16).to_le_bytes());
                buffer.extend(0u16.to_le_bytes()); // extra length
            };
            out.extend(LOCAL_SIGNATURE.to_le_bytes());
            common(&mut out);
            out.extend(file.name.as_bytes());
            out.extend(&packed);
            directory.extend(DIRECTORY_SIGNATURE.to_le_bytes());
            directory.extend(20u16.to_le_bytes()); // version made by
            common(&mut directory);
            directory.extend([0; 6]); // comment length, disk, internal attributes
            directory.extend(0u32.to_le_bytes()); // external attributes
            directory.extend(header.to_le_bytes());
            directory.extend(file.name.as_bytes());
        }
        let offset = out.len() as u32;
        out.extend(&directory);
        out.extend(END_SIGNATURE.to_le_bytes());
        out.extend([0; 4]); // disks
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((directory.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        out.extend(0u16.to_le_bytes()); // comment length
        out
    }

    fn stored<'a>(name: &'a str, data: &'a [u8]) -> File<'a> {
        File {
            name,
            data,
            deflate: false,
        }
    }

    fn deflated<'a>(name: &'a str, data: &'a [u8]) -> File<'a> {
        File {
            name,
            data,
            deflate: true,
        }
    }

    /// The offset of the central directory entry of the `index`th file.
    fn directory_entry(bytes: &[u8], index: usize) -> usize {
        let end = find_end(bytes).unwrap();
        let mut at = to_usize(u32_at(bytes, end + 16).unwrap());
        for _ in 0..index {
            let lens: usize = [28, 30, 32]
                .iter()
                .map(|offset| usize::from(u16_at(bytes, at + offset).unwrap()))
                .sum();
            at += DIRECTORY_LEN + lens;
        }
        at
    }

    fn set_u16(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        // The check value of CRC-32/ISO-HDLC for "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn reads_stored_and_deflated_entries_by_name() {
        let text = "Zahlungen ".repeat(1000);
        let bytes = build(&[
            stored(
                "mimetype",
                b"application/vnd.oasis.opendocument.spreadsheet",
            ),
            deflated("content.xml", text.as_bytes()),
        ]);
        let archive = Archive::open(&bytes, LIMITS).unwrap();
        assert!(archive.contains("content.xml"));
        assert!(!archive.contains("styles.xml"));
        assert_eq!(
            archive.read("mimetype", 100).unwrap().unwrap(),
            b"application/vnd.oasis.opendocument.spreadsheet"
        );
        assert_eq!(
            archive.read("content.xml", text.len()).unwrap().unwrap(),
            text.as_bytes()
        );
        assert_eq!(archive.read("styles.xml", 100).unwrap(), None);
    }

    #[test]
    fn reads_an_archive_with_a_comment_and_a_data_descriptor() {
        let mut bytes = build(&[deflated("content.xml", b"<a/>")]);
        // A writer that streams sets bit 3 and zeroes the local sizes; the
        // directory's sizes count.
        set_u16(&mut bytes, 6, 1 << 3);
        set_u32(&mut bytes, 14, 0);
        set_u32(&mut bytes, 18, 0);
        set_u32(&mut bytes, 22, 0);
        let end = bytes.len() - END_LEN;
        set_u16(&mut bytes, end + 20, 5);
        bytes.extend(b"hallo");
        let archive = Archive::open(&bytes, LIMITS).unwrap();
        assert_eq!(archive.read("content.xml", 10).unwrap().unwrap(), b"<a/>");
    }

    #[test]
    fn refuses_what_is_not_a_zip_archive() {
        for bytes in [&b""[..], b"Datum;Betrag\n", b"PK\x03\x04 truncated"] {
            assert_eq!(Archive::open(bytes, LIMITS).err(), Some(ZipError::Damaged));
        }
        let bytes = build(&[stored("a", b"x")]);
        let truncated = &bytes[..bytes.len() - 1];
        assert_eq!(
            Archive::open(truncated, LIMITS).err(),
            Some(ZipError::Damaged)
        );
    }

    #[test]
    fn refuses_more_entries_than_the_limit_before_reading_them() {
        let names: Vec<String> = (0..11).map(|index| format!("f{index}")).collect();
        let files: Vec<File<'_>> = names.iter().map(|name| stored(name, b"")).collect();
        let bytes = build(&files);
        assert_eq!(
            Archive::open(&bytes, LIMITS).err(),
            Some(ZipError::TooManyEntries { limit: 10 })
        );
        assert!(Archive::open(&bytes[..], ZipLimits { max_entries: 11 }).is_ok());
    }

    #[test]
    fn refuses_a_name_that_appears_twice() {
        let bytes = build(&[stored("content.xml", b"a"), stored("content.xml", b"b")]);
        assert_eq!(Archive::open(&bytes, LIMITS).err(), Some(ZipError::Damaged));
    }

    #[test]
    fn refuses_an_entry_declared_larger_than_the_cap_without_unpacking_it() {
        let bytes = build(&[deflated("content.xml", &[b'a'; 1000])]);
        let archive = Archive::open(&bytes, LIMITS).unwrap();
        assert_eq!(
            archive.read("content.xml", 999).err(),
            Some(ZipError::TooLarge { limit: 999 })
        );
        assert!(archive.read("content.xml", 1000).is_ok());
    }

    #[test]
    fn a_bomb_that_understates_its_size_stops_at_the_declared_size() {
        // A megabyte of zeros packs into about a kilobyte. The headers
        // claim 100 bytes, which is below the cap, so only inflating can
        // tell; it must stop there instead of filling memory.
        let zeros = vec![0u8; 1024 * 1024];
        let mut bytes = build(&[deflated("content.xml", &zeros)]);
        let entry = directory_entry(&bytes, 0);
        set_u32(&mut bytes, entry + 24, 100);
        let archive = Archive::open(&bytes, LIMITS).unwrap();
        assert_eq!(
            archive.read("content.xml", 64 * 1024 * 1024).err(),
            Some(ZipError::Damaged)
        );
    }

    #[test]
    fn refuses_entries_whose_size_or_checksum_disagrees() {
        let mut overstated = build(&[deflated("content.xml", b"<a/>")]);
        let entry = directory_entry(&overstated, 0);
        set_u32(&mut overstated, entry + 24, 5);
        let mut wrong_crc = build(&[stored("content.xml", b"<a/>")]);
        let entry = directory_entry(&wrong_crc, 0);
        set_u32(&mut wrong_crc, entry + 16, 1);
        let mut stored_size = build(&[stored("content.xml", b"<a/>")]);
        let entry = directory_entry(&stored_size, 0);
        set_u32(&mut stored_size, entry + 24, 3);
        let mut beyond_end = build(&[stored("content.xml", b"<a/>")]);
        let entry = directory_entry(&beyond_end, 0);
        set_u32(&mut beyond_end, entry + 20, 1000);
        set_u32(&mut beyond_end, entry + 24, 1000);
        for bytes in [overstated, wrong_crc, stored_size, beyond_end] {
            let archive = Archive::open(&bytes, LIMITS).unwrap();
            assert_eq!(
                archive.read("content.xml", 2000).err(),
                Some(ZipError::Damaged)
            );
        }
    }

    #[test]
    fn refuses_a_local_header_that_names_another_file() {
        let mut bytes = build(&[stored("content.xml", b"<a/>")]);
        bytes[LOCAL_LEN] = b'C';
        let archive = Archive::open(&bytes, LIMITS).unwrap();
        assert_eq!(
            archive.read("content.xml", 10).err(),
            Some(ZipError::Damaged)
        );
    }

    #[test]
    fn refuses_encrypted_entries() {
        for flag in [ENCRYPTED, STRONG_ENCRYPTION] {
            let mut bytes = build(&[stored("content.xml", b"<a/>")]);
            let entry = directory_entry(&bytes, 0);
            set_u16(&mut bytes, entry + 8, flag);
            let archive = Archive::open(&bytes, LIMITS).unwrap();
            assert_eq!(
                archive.read("content.xml", 10).err(),
                Some(ZipError::Encrypted)
            );
        }
    }

    #[test]
    fn refuses_other_methods_zip64_and_several_disks() {
        let mut bzip2 = build(&[stored("content.xml", b"<a/>")]);
        let entry = directory_entry(&bzip2, 0);
        set_u16(&mut bzip2, entry + 10, 12);
        let archive = Archive::open(&bzip2, LIMITS).unwrap();
        assert_eq!(
            archive.read("content.xml", 10).err(),
            Some(ZipError::Unsupported)
        );

        let mut zip64 = build(&[stored("content.xml", b"<a/>")]);
        let entry = directory_entry(&zip64, 0);
        set_u32(&mut zip64, entry + 24, u32::MAX);
        assert_eq!(
            Archive::open(&zip64, LIMITS).err(),
            Some(ZipError::Unsupported)
        );

        let mut disks = build(&[stored("content.xml", b"<a/>")]);
        let end = disks.len() - END_LEN;
        set_u16(&mut disks, end + 4, 1);
        assert_eq!(
            Archive::open(&disks, LIMITS).err(),
            Some(ZipError::Unsupported)
        );
    }
}
