//! Conquest of Azeroth client attestation, ported from ClientAttestation.scala on master.
//! Design and wire format: that file's header comment (proof = HMAC over measured client code).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use hmac::{Hmac, KeyInit as _, Mac as _};
use sha2::{Digest as _, Sha256};
use tracing::{error, info, warn};

pub const PROTOCOL_VERSION: u8 = 1;
pub const NONCE_SIZE: usize = 32;
pub const CHALLENGE_SIZE: usize = 1 + 1 + 4 + NONCE_SIZE;
pub const BUILD_TAG_SIZE: usize = 16;
const PURPOSE_LOGIN: u8 = 1;
const PURPOSE_HEARTBEAT: u8 = 2;
const RANGE_COUNT: u32 = 8;
const MIN_RANGE_SIZE: u64 = 256;
const MAX_RANGE_SIZE: u64 = 2048;
const MAX_HWID_COMPONENTS: usize = 8;
const MAX_IMAGE_SIZE: u64 = 1 << 30;
const MAX_SECTIONS: u64 = 96;
const MAX_FIXUPS: usize = 8 << 20;
const SECTION_EXECUTE: u64 = 0x2000_0000;
const SECTION_WRITE: u64 = 0x8000_0000;
const DIRECTORY_BASE_RELOC: u64 = 5;
const DIRECTORY_IAT: u64 = 12;
const RELOC_ABSOLUTE: u64 = 0;
const RELOC_HIGH_LOW: u64 = 3;
const RELOC_DIR64: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Region {
    rva: u64,
    size: u64,
}

/// What an answer needs of an approved build: its tag, its digest and its measured sections.
pub struct Build {
    tag: [u8; BUILD_TAG_SIZE],
    digest: [u8; 32],
    regions: Vec<Region>,
    region_bytes: Vec<Vec<u8>>,
}

impl Build {
    #[must_use]
    pub fn tag_hex(&self) -> String {
        self.tag.iter().fold(String::with_capacity(32), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }

    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

struct Headers {
    is64: bool,
    machine: u64,
    section_count: u64,
    time_date_stamp: u64,
    size_of_image: u64,
    header_size: u64,
    image_base: u64,
    section_table: u64,
    reloc_directory: Region,
    iat_directory: Region,
}

struct Section {
    virtual_size: u64,
    virtual_address: u64,
    raw_size: u64,
    raw_pointer: u64,
    characteristics: u64,
}

#[derive(Clone, Copy)]
struct Fixup {
    rva: u64,
    width: u64,
}

type Res<T> = Result<T, String>;

fn refuse<T>(reason: &str) -> Res<T> {
    Err(reason.to_owned())
}

fn idx(at: u64) -> Res<usize> {
    usize::try_from(at).map_err(|_| "truncated file".to_owned())
}

fn u16_at(data: &[u8], at: u64) -> Res<u64> {
    let at = idx(at)?;
    let b = data.get(at..at + 2).ok_or("truncated file")?;
    Ok(u64::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32_at(data: &[u8], at: u64) -> Res<u64> {
    Ok(u16_at(data, at)? | (u16_at(data, at + 2)? << 16))
}

fn u64_at(data: &[u8], at: u64) -> Res<u64> {
    Ok(u32_at(data, at)? | (u32_at(data, at + 4)? << 32))
}

fn inside(rva: u64, size: u64, limit: u64) -> bool {
    rva <= limit && size <= limit - rva
}

fn le32(value: u64) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&value.to_le_bytes()[..4]);
    out
}

fn hmac(key: &[u8]) -> Hmac<Sha256> {
    <Hmac<Sha256>>::new_from_slice(key).unwrap_or_else(|_| unreachable!("HMAC takes any key length"))
}

/// The build named by attestation_build (a file, or the newest file of a folder), measured once.
#[must_use]
pub fn load_configured(configured: Option<&Path>) -> Option<Build> {
    let path = build_file(configured?)?;
    match std::fs::read(&path) {
        Err(e) => {
            error!(
                "Client attestation is off: {} cannot be read ({e})",
                path.display()
            );
            None
        }
        Ok(bytes) => match load(&bytes) {
            Ok(build) => {
                info!(
                    "Client attestation ready: {}, build tag {}",
                    path.display(),
                    build.tag_hex()
                );
                Some(build)
            }
            Err(reason) => {
                error!(
                    "Client attestation is off: {} cannot be measured ({reason})",
                    path.display()
                );
                None
            }
        },
    }
}

fn build_file(configured: &Path) -> Option<PathBuf> {
    if !configured.is_dir() {
        if !configured.exists() {
            error!(
                "Client attestation is off: {} does not exist",
                configured.display()
            );
            return None;
        }
        return Some(configured.to_path_buf());
    }
    let files: Vec<_> = std::fs::read_dir(configured)
        .map(|it| it.filter_map(Result::ok).filter(|e| e.path().is_file()).collect())
        .unwrap_or_default();
    if files.is_empty() {
        warn!(
            "Client attestation is off: no client program in {}. The server will disconnect the bot once it enforces the check.",
            configured.display()
        );
        return None;
    }
    if files.len() > 1 {
        warn!(
            "{} holds {} files; using the newest",
            configured.display(),
            files.len()
        );
    }
    files
        .iter()
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(std::fs::DirEntry::path)
}

/// Measures a client program file the way the server measures its approved copy.
pub fn load(file: &[u8]) -> Result<Build, String> {
    let headers = read_headers(file)?;
    let image = map_file(file, &headers)?;
    let mut regions = Vec::new();
    for i in 0..headers.section_count {
        let section = read_section(&image, &headers, i)?;
        if !inside(
            section.virtual_address,
            section.virtual_size,
            headers.size_of_image,
        ) {
            return refuse("section outside the image");
        }
        if section.characteristics & SECTION_EXECUTE != 0 {
            if section.characteristics & SECTION_WRITE != 0 {
                return refuse("writable executable section");
            }
            if section.virtual_size == 0 {
                return refuse("empty executable section");
            }
            regions.push(Region {
                rva: section.virtual_address,
                size: section.virtual_size,
            });
        }
    }
    if regions.is_empty() {
        return refuse("no executable section");
    }
    regions.sort_by_key(|r| r.rva);
    if regions.windows(2).any(|w| w[1].rva < w[0].rva + w[0].size) {
        return refuse("overlapping executable sections");
    }

    let masks = iat_masks(&headers, &regions)?;
    let fixups = read_fixups(&image, &headers, &regions)?;
    let region_bytes = measured_bytes(&image, &headers, &regions, &masks, &fixups)?;

    let mut digest = Sha256::new();
    digest.update(b"coa-warden image v1");
    digest.update(le32(regions.len() as u64));
    for (region, bytes) in regions.iter().zip(&region_bytes) {
        digest.update(le32(region.rva));
        digest.update(le32(region.size));
        digest.update(bytes);
    }
    let mut tag = Sha256::new();
    tag.update(b"coa-warden build v1");
    tag.update(le32(u64::from(headers.is64)));
    tag.update(le32(headers.machine));
    tag.update(le32(headers.time_date_stamp));
    tag.update(le32(headers.size_of_image));
    tag.update(le32(regions.len() as u64));
    for region in &regions {
        tag.update(le32(region.rva));
        tag.update(le32(region.size));
    }
    tag.update(le32(masks.len() as u64));
    tag.update(le32(fixups.len() as u64));
    let tag = tag.finalize();
    let mut tag_out = [0u8; BUILD_TAG_SIZE];
    tag_out.copy_from_slice(&tag[..BUILD_TAG_SIZE]);
    Ok(Build {
        tag: tag_out,
        digest: digest.finalize().into(),
        regions,
        region_bytes,
    })
}

/// The parts of the import address table inside measured code: the loader rewrites them.
fn iat_masks(headers: &Headers, regions: &[Region]) -> Res<Vec<Region>> {
    let mut masks = Vec::new();
    let iat = headers.iat_directory;
    if iat.size != 0 {
        if !inside(iat.rva, iat.size, headers.size_of_image) {
            return refuse("import address table outside the image");
        }
        for region in regions {
            let start = iat.rva.max(region.rva);
            let end = (iat.rva + iat.size).min(region.rva + region.size);
            if start < end {
                masks.push(Region {
                    rva: start,
                    size: end - start,
                });
            }
        }
    }

    Ok(masks)
}

/// Each region's bytes with relocations undone and the import address table zeroed.
fn measured_bytes(
    image: &[u8],
    headers: &Headers,
    regions: &[Region],
    masks: &[Region],
    fixups: &[Fixup],
) -> Res<Vec<Vec<u8>>> {
    let mut region_bytes = Vec::with_capacity(regions.len());
    for region in regions {
        let (from, to) = (idx(region.rva)?, idx(region.rva + region.size)?);
        let mut bytes = image[from..to].to_vec();
        let first = fixups.partition_point(|f| f.rva < region.rva);
        for fixup in fixups[first..]
            .iter()
            .take_while(|f| f.rva < region.rva + region.size)
        {
            let at = idx(fixup.rva - region.rva)?;
            if fixup.width == 8 {
                let v = u64_at(image, fixup.rva)?.wrapping_sub(headers.image_base);
                bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
            } else {
                let v = u32_at(image, fixup.rva)?.wrapping_sub(headers.image_base & 0xFFFF_FFFF);
                bytes[at..at + 4].copy_from_slice(&le32(v));
            }
        }
        for mask in masks {
            let start = mask.rva.max(region.rva);
            let end = (mask.rva + mask.size).min(region.rva + region.size);
            if start < end {
                bytes[idx(start - region.rva)?..idx(end - region.rva)?].fill(0);
            }
        }
        region_bytes.push(bytes);
    }
    Ok(region_bytes)
}

/// The answer to a challenge, or None when the challenge is malformed.
/// `hwid` holds the kind and hash of each hardware ID component sent at login.
#[must_use]
pub fn respond(
    build: &Build,
    challenge: &[u8],
    session_key: &[u8],
    hwid: &[(u8, [u8; 32])],
) -> Option<Vec<u8>> {
    if challenge.len() != CHALLENGE_SIZE || session_key.is_empty() || hwid.len() > MAX_HWID_COMPONENTS {
        return None;
    }
    let (version, purpose) = (challenge[0], challenge[1]);
    if version != PROTOCOL_VERSION || (purpose != PURPOSE_LOGIN && purpose != PURPOSE_HEARTBEAT) {
        return None;
    }
    let sequence = u32_at(challenge, 2).ok()?;
    let nonce = &challenge[6..6 + NONCE_SIZE];

    let mut key_mac = hmac(session_key);
    key_mac.update(b"coa-warden attestation key v1");
    let key = key_mac.finalize().into_bytes();
    let ranges = derive_ranges(nonce, &build.regions);

    let mut mac = hmac(&key);
    mac.update(b"coa-warden response v1");
    mac.update(&le32(u64::from(version)));
    mac.update(&le32(u64::from(purpose)));
    mac.update(&le32(sequence));
    mac.update(nonce);
    mac.update(&build.tag);
    mac.update(&build.digest);
    mac.update(&le32(hwid.len() as u64));
    for (kind, hash) in hwid {
        mac.update(&le32(u64::from(*kind)));
        mac.update(hash);
    }
    mac.update(&le32(ranges.len() as u64));
    for range in &ranges {
        mac.update(&le32(range.rva));
        mac.update(&le32(range.size));
        mac.update(&read_range(build, *range));
    }

    let mut out = vec![PROTOCOL_VERSION];
    out.extend_from_slice(&le32(sequence));
    out.extend_from_slice(&build.tag);
    out.push(u8::try_from(hwid.len()).ok()?);
    for (kind, hash) in hwid {
        out.push(*kind);
        out.extend_from_slice(hash);
    }
    out.extend_from_slice(&mac.finalize().into_bytes());
    Some(out)
}

fn derive_ranges(nonce: &[u8], regions: &[Region]) -> Vec<Region> {
    let total: u64 = regions.iter().map(|r| r.size).sum();
    if total == 0 {
        return Vec::new();
    }
    (0..RANGE_COUNT)
        .filter_map(|index| {
            let mut hash = Sha256::new();
            hash.update(b"coa-warden range v1");
            hash.update(nonce);
            hash.update(le32(u64::from(index)));
            let digest = hash.finalize();
            let mut position = u64_at(&digest, 0).ok()? % total;
            let wanted = MIN_RANGE_SIZE + u32_at(&digest, 8).ok()? % (MAX_RANGE_SIZE - MIN_RANGE_SIZE + 1);
            for region in regions {
                if position >= region.size {
                    position -= region.size;
                } else {
                    return Some(Region {
                        rva: region.rva + position,
                        size: wanted.min(region.size - position),
                    });
                }
            }
            None
        })
        .collect()
}

fn read_range(build: &Build, range: Region) -> Vec<u8> {
    build
        .regions
        .iter()
        .position(|r| range.rva >= r.rva && range.rva - r.rva < r.size)
        .and_then(|i| {
            let from = usize::try_from(range.rva - build.regions[i].rva).ok()?;
            let len = usize::try_from(range.size).ok()?;
            build.region_bytes[i].get(from..from + len).map(<[u8]>::to_vec)
        })
        .unwrap_or_else(|| vec![0; usize::try_from(range.size).unwrap_or(0)])
}

fn read_headers(data: &[u8]) -> Res<Headers> {
    let size = data.len() as u64;
    if size < 0x40 || data[0] != b'M' || data[1] != b'Z' {
        return refuse("not a PE image");
    }
    let pe = u32_at(data, 0x3C)?;
    if pe + 24 > size || u32_at(data, pe)? != 0x0000_4550 {
        return refuse("missing PE signature");
    }
    let coff = pe + 4;
    let machine = u16_at(data, coff)?;
    let section_count = u16_at(data, coff + 2)?;
    let time_date_stamp = u32_at(data, coff + 4)?;
    let optional_size = u16_at(data, coff + 16)?;
    let opt = pe + 24;
    if opt + optional_size > size || optional_size < 96 {
        return refuse("truncated optional header");
    }
    let (is64, image_base, directory_count_offset, directory_offset) = match u16_at(data, opt)? {
        0x10b => (false, u32_at(data, opt + 28)?, 92, 96),
        0x20b => (true, u64_at(data, opt + 24)?, 108, 112),
        _ => return refuse("unknown optional header"),
    };
    if optional_size < directory_offset {
        return refuse("truncated optional header");
    }
    let size_of_image = u32_at(data, opt + 56)?;
    let header_size = u32_at(data, opt + 60)?;
    let directory_count = u32_at(data, opt + directory_count_offset)?;
    let directory = |index: u64| -> Res<Region> {
        if index >= directory_count || directory_offset + (index + 1) * 8 > optional_size {
            Ok(Region { rva: 0, size: 0 })
        } else {
            let at = opt + directory_offset + index * 8;
            Ok(Region {
                rva: u32_at(data, at)?,
                size: u32_at(data, at + 4)?,
            })
        }
    };
    let section_table = opt + optional_size;
    if section_count == 0 || section_count > MAX_SECTIONS {
        return refuse("unreasonable section count");
    }
    if section_table + section_count * 40 > size {
        return refuse("truncated section table");
    }
    if size_of_image == 0 || size_of_image > MAX_IMAGE_SIZE {
        return refuse("unreasonable image size");
    }
    Ok(Headers {
        is64,
        machine,
        section_count,
        time_date_stamp,
        size_of_image,
        header_size,
        image_base,
        section_table,
        reloc_directory: directory(DIRECTORY_BASE_RELOC)?,
        iat_directory: directory(DIRECTORY_IAT)?,
    })
}

fn read_section(data: &[u8], headers: &Headers, index: u64) -> Res<Section> {
    let s = headers.section_table + index * 40;
    Ok(Section {
        virtual_size: u32_at(data, s + 8)?,
        virtual_address: u32_at(data, s + 12)?,
        raw_size: u32_at(data, s + 16)?,
        raw_pointer: u32_at(data, s + 20)?,
        characteristics: u32_at(data, s + 36)?,
    })
}

/// Lays the file out by RVA the way the loader does, without relocating it.
fn map_file(file: &[u8], headers: &Headers) -> Res<Vec<u8>> {
    let file_size = file.len() as u64;
    if headers.header_size > file_size
        || headers.header_size > headers.size_of_image
        || headers.section_table + headers.section_count * 40 > headers.header_size
    {
        return refuse("headers do not fit the file");
    }
    let mut mapped = vec![0u8; idx(headers.size_of_image)?];
    let head = idx(headers.header_size)?;
    mapped[..head].copy_from_slice(&file[..head]);
    for index in 0..headers.section_count {
        let s = read_section(file, headers, index)?;
        if !inside(s.virtual_address, s.virtual_size, headers.size_of_image) {
            return refuse("section outside the image");
        }
        if s.virtual_address < headers.header_size && s.virtual_size != 0 {
            return refuse("section overlaps the headers");
        }
        let stored = s.raw_size.min(s.virtual_size);
        if stored != 0 {
            if !inside(s.raw_pointer, stored, file_size) {
                return refuse("section data outside the file");
            }
            let (src, dst, n) = (idx(s.raw_pointer)?, idx(s.virtual_address)?, idx(stored)?);
            mapped[dst..dst + n].copy_from_slice(&file[src..src + n]);
        }
    }
    Ok(mapped)
}

/// The relocated addresses inside the measured regions, sorted by RVA.
fn read_fixups(image: &[u8], headers: &Headers, regions: &[Region]) -> Res<Vec<Fixup>> {
    let directory = headers.reloc_directory;
    let mut fixups = Vec::new();
    if directory.size == 0 {
        return Ok(fixups);
    }
    if !inside(directory.rva, directory.size, headers.size_of_image) {
        return refuse("relocation directory outside the image");
    }
    let region_of = |rva: u64| regions.iter().find(|r| rva >= r.rva && rva - r.rva < r.size);
    let mut offset = 0;
    while directory.size - offset >= 8 {
        let page_rva = u32_at(image, directory.rva + offset)?;
        let block_size = u32_at(image, directory.rva + offset + 4)?;
        if page_rva == 0 && block_size == 0 {
            break;
        }
        if block_size < 8 || block_size & 1 != 0 || block_size > directory.size - offset {
            return refuse("malformed relocation block");
        }
        let mut entry = 8;
        while entry < block_size {
            let raw = u16_at(image, directory.rva + offset + entry)?;
            let reloc_type = raw >> 12;
            if reloc_type != RELOC_ABSOLUTE {
                let rva = page_rva + (raw & 0xFFF);
                if rva >= headers.size_of_image {
                    return refuse("relocation outside the image");
                }
                let region = region_of(rva);
                let width = match reloc_type {
                    RELOC_HIGH_LOW => 4,
                    RELOC_DIR64 => 8,
                    _ => 0,
                };
                if width == 0 {
                    if region.is_some() {
                        return refuse("unsupported relocation type in measured code");
                    }
                } else {
                    let end = rva + width;
                    match region {
                        None => {
                            if regions.iter().any(|o| rva < o.rva && end > o.rva) {
                                return refuse("relocation straddles measured code");
                            }
                        }
                        Some(found) => {
                            if end > found.rva + found.size {
                                return refuse("relocation straddles measured code");
                            }
                            if fixups.len() >= MAX_FIXUPS {
                                return refuse("too many relocations");
                            }
                            fixups.push(Fixup { rva, width });
                        }
                    }
                }
            }
            entry += 2;
        }
        offset += block_size;
    }
    fixups.sort_by_key(|f| f.rva);
    if fixups.windows(2).any(|w| w[1].rva < w[0].rva + w[0].width) {
        return refuse("overlapping relocations");
    }
    Ok(fixups)
}
