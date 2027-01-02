//! A small reader for Windows executables (PE): the machine type and the
//! DLLs the program imports, directly or delay-loaded. That is all ReShade's
//! own installer looks at to pick the DLL it installs as.
//!
//! Executables are untrusted input and can be hundreds of megabytes, so the
//! reader seeks to the few structures it needs, bounds every count and
//! offset, and never reads a whole file.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result, bail};

/// Processor architecture of an executable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Machine {
    X86,
    X64,
    Arm64,
    Other,
}

impl Machine {
    fn from_raw(raw: u16) -> Self {
        match raw {
            0x014c => Machine::X86,
            0x8664 => Machine::X64,
            0xaa64 => Machine::Arm64,
            _ => Machine::Other,
        }
    }
}

/// What a PE file says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeInfo {
    pub machine: Machine,
    /// True when the COFF header has `IMAGE_FILE_DLL` (`0x2000`) set.
    pub is_dll: bool,
    /// Imported DLL names in lower case, direct imports first, without
    /// duplicates.
    pub imports: Vec<String>,
}

/// Decoded `VS_FIXEDFILEINFO` file version (`major.minor.build.revision`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PeFileVersion {
    pub major: u16,
    pub minor: u16,
    pub build: u16,
    pub revision: u16,
}

impl std::fmt::Display for PeFileVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}",
            self.major, self.minor, self.build, self.revision
        )
    }
}

/// Import descriptors read at most; real programs import a few dozen DLLs.
const MAX_DESCRIPTORS: usize = 4096;
/// Export name entries read at most when scanning for named symbols.
const MAX_EXPORTS: usize = 8192;
/// Resource directory entries read at most per table level.
const MAX_RSRC_ENTRIES: usize = 64;
/// Maximum `RT_VERSION` resource payload inspected (64 KiB).
const MAX_VERSION_RSRC_BYTES: usize = 64 * 1024;
/// Sections read at most (the format allows 96 in practice).
const MAX_SECTIONS: usize = 96;
/// Longest DLL or export name read.
const MAX_NAME: usize = 256;
/// Win32 resource type `RT_VERSION`.
const RT_VERSION: u32 = 16;
/// `VS_FIXEDFILEINFO` magic signature (`0xFEEF04BD`).
const VS_FIXEDFILEINFO_SIG: u32 = 0xfeef_04bd;

/// Random access to the bytes of a file.
trait Source {
    fn read_at(&mut self, offset: u64, len: usize) -> io::Result<Vec<u8>>;
}

impl Source for &[u8] {
    fn read_at(&mut self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if start >= self.len() {
            return Ok(Vec::new());
        }
        let end = start.saturating_add(len).min(self.len());
        Ok(self[start..end].to_vec())
    }
}

impl Source for File {
    fn read_at(&mut self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        self.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::with_capacity(len);
        self.by_ref().take(len as u64).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

#[derive(Debug, Clone, Copy)]
struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_offset: u32,
    raw_size: u32,
}

struct Image<S> {
    src: S,
    sections: Vec<Section>,
    image_base: u64,
}

impl<S: Source> Image<S> {
    /// File offset of a relative virtual address.
    fn offset(&self, rva: u32) -> Option<u64> {
        self.sections.iter().find_map(|s| {
            let size = s.virtual_size.max(s.raw_size);
            let inside = rva >= s.virtual_address && rva - s.virtual_address < size;
            let delta = rva.checked_sub(s.virtual_address)?;
            (inside && delta < s.raw_size).then(|| u64::from(s.raw_offset) + u64::from(delta))
        })
    }

    fn read_rva(&mut self, rva: u32, len: usize) -> Option<Vec<u8>> {
        let at = self.offset(rva)?;
        let bytes = self.src.read_at(at, len).ok()?;
        (bytes.len() == len).then_some(bytes)
    }

    fn name_at(&mut self, rva: u32) -> Option<String> {
        let at = self.offset(rva)?;
        let bytes = self.src.read_at(at, MAX_NAME).ok()?;
        let end = bytes.iter().position(|&b| b == 0)?;
        let name = std::str::from_utf8(&bytes[..end]).ok()?;
        (!name.is_empty() && name.is_ascii()).then(|| name.to_ascii_lowercase())
    }
}

/// Read the machine type, DLL flag, and imports of the executable at `path`.
pub fn read_file(path: &Path) -> Result<PeInfo> {
    let file = File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    parse(file).with_context(|| format!("{} is not a Windows program", path.display()))
}

/// [`read_file`] over bytes in memory.
pub fn read_bytes(bytes: &[u8]) -> Result<PeInfo> {
    parse(bytes)
}

/// Read the `VS_FIXEDFILEINFO` file version from a PE file on disk without
/// loading the entire file into memory.
pub(crate) fn read_file_version(path: &Path) -> Option<PeFileVersion> {
    let file = File::open(path).ok()?;
    parse_version(file)
}

/// [`read_file_version`] over bytes in memory.
#[cfg(test)]
pub(crate) fn read_file_version_bytes(bytes: &[u8]) -> Option<PeFileVersion> {
    parse_version(bytes)
}

/// Return the subset of `wanted` symbol names exported by the PE file at `path`
/// (matched ASCII case-insensitively, preserving the canonical spelling from
/// `wanted`).
pub(crate) fn has_named_exports(path: &Path, wanted: &[&str]) -> Vec<String> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    parse_named_exports(file, wanted)
}

/// [`has_named_exports`] over bytes in memory.
#[cfg(test)]
pub(crate) fn has_named_exports_bytes(bytes: &[u8], wanted: &[&str]) -> Vec<String> {
    if wanted.is_empty() {
        return Vec::new();
    }
    parse_named_exports(bytes, wanted)
}

struct ParsedHeaders<S> {
    machine: Machine,
    is_dll: bool,
    exports_dir: Option<(u32, u32)>,
    imports_dir: Option<(u32, u32)>,
    rsrc_dir: Option<(u32, u32)>,
    delay_dir: Option<(u32, u32)>,
    image: Image<S>,
}

fn parse_headers<S: Source>(mut src: S) -> Result<ParsedHeaders<S>> {
    let dos = src.read_at(0, 64)?;
    if dos.get(..2) != Some(b"MZ") {
        bail!("no DOS header");
    }
    let pe_at = u64::from(u32_at(&dos, 0x3c).context("truncated DOS header")?);
    // COFF header (24 bytes with the signature), then the optional header.
    let coff = src.read_at(pe_at, 24)?;
    if coff.get(..4) != Some(b"PE\0\0") {
        bail!("no PE signature");
    }
    let machine = Machine::from_raw(u16_at(&coff, 4).context("truncated COFF header")?);
    let sections = usize::from(u16_at(&coff, 6).context("truncated COFF header")?);
    let optional_size = usize::from(u16_at(&coff, 20).context("truncated COFF header")?);
    let characteristics = u16_at(&coff, 22).context("truncated COFF header")?;
    let is_dll = (characteristics & 0x2000) != 0;
    let optional = src.read_at(pe_at + 24, optional_size)?;
    if optional.len() != optional_size {
        bail!("truncated optional header");
    }
    let (image_base, dirs_count_at, dirs_at) = match u16_at(&optional, 0) {
        Some(0x10b) => (u64::from(u32_at(&optional, 28).unwrap_or(0)), 92, 96),
        Some(0x20b) => (u64_at(&optional, 24).unwrap_or(0), 108, 112),
        _ => bail!("unknown optional header"),
    };
    let dirs_count = u32_at(&optional, dirs_count_at).unwrap_or(0) as usize;
    let directory = |index: usize| -> Option<(u32, u32)> {
        if index >= dirs_count {
            return None;
        }
        let at = dirs_at + index * 8;
        let rva = u32_at(&optional, at)?;
        let size = u32_at(&optional, at + 4)?;
        (rva != 0).then_some((rva, size))
    };
    let exports_dir = directory(0);
    let imports_dir = directory(1);
    let rsrc_dir = directory(2);
    let delay_dir = directory(13);

    let table_at = pe_at + 24 + optional_size as u64;
    let count = sections.min(MAX_SECTIONS);
    let table = src.read_at(table_at, count * 40)?;
    let sections = table
        .as_chunks::<40>()
        .0
        .iter()
        .filter_map(|s| {
            Some(Section {
                virtual_size: u32_at(s, 8)?,
                virtual_address: u32_at(s, 12)?,
                raw_size: u32_at(s, 16)?,
                raw_offset: u32_at(s, 20)?,
            })
        })
        .collect();
    let image = Image {
        src,
        sections,
        image_base,
    };
    Ok(ParsedHeaders {
        machine,
        is_dll,
        exports_dir,
        imports_dir,
        rsrc_dir,
        delay_dir,
        image,
    })
}

fn parse<S: Source>(src: S) -> Result<PeInfo> {
    let ParsedHeaders {
        machine,
        is_dll,
        imports_dir,
        delay_dir,
        mut image,
        ..
    } = parse_headers(src)?;

    let mut imports: Vec<String> = Vec::new();
    let mut push = |name: String| {
        if !imports.contains(&name) {
            imports.push(name);
        }
    };
    if let Some((rva, _)) = imports_dir {
        for i in 0..MAX_DESCRIPTORS {
            let Some(desc) = image.read_rva(rva.saturating_add((i * 20) as u32), 20) else {
                break;
            };
            if desc.iter().all(|&b| b == 0) {
                break;
            }
            if let Some(name) = u32_at(&desc, 12).and_then(|n| image.name_at(n)) {
                push(name);
            }
        }
    }
    if let Some((rva, _)) = delay_dir {
        for i in 0..MAX_DESCRIPTORS {
            let Some(desc) = image.read_rva(rva.saturating_add((i * 32) as u32), 32) else {
                break;
            };
            if desc.iter().all(|&b| b == 0) {
                break;
            }
            let attributes = u32_at(&desc, 0).unwrap_or(0);
            let Some(mut name) = u32_at(&desc, 4) else {
                break;
            };
            // Old linkers wrote virtual addresses rather than RVAs here.
            if attributes & 1 == 0 && u64::from(name) >= image.image_base && image.image_base > 0 {
                name = u32::try_from(u64::from(name) - image.image_base).unwrap_or(0);
            }
            if let Some(name) = image.name_at(name) {
                push(name);
            }
        }
    }
    Ok(PeInfo {
        machine,
        is_dll,
        imports,
    })
}

fn parse_named_exports<S: Source>(src: S, wanted: &[&str]) -> Vec<String> {
    let Ok(ParsedHeaders {
        exports_dir: Some((rva, _)),
        mut image,
        ..
    }) = parse_headers(src)
    else {
        return Vec::new();
    };
    let Some(dir) = image.read_rva(rva, 40) else {
        return Vec::new();
    };
    let num_names = u32_at(&dir, 24).unwrap_or(0) as usize;
    let names_rva = u32_at(&dir, 32).unwrap_or(0);
    if num_names == 0 || names_rva == 0 {
        return Vec::new();
    }
    let count = num_names.min(MAX_EXPORTS);
    let Some(table) = image.read_rva(names_rva, count * 4) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for chunk in table.as_chunks::<4>().0 {
        let name_rva = u32::from_le_bytes(*chunk);
        let Some(name) = image.name_at(name_rva) else {
            continue;
        };
        for &target in wanted {
            if name.eq_ignore_ascii_case(target) && !found.iter().any(|s: &String| s == target) {
                found.push(target.to_string());
            }
        }
        if found.len() == wanted.len() {
            break;
        }
    }
    found
}

fn read_rsrc_entries<S: Source>(
    image: &mut Image<S>,
    rsrc_base: u32,
    rel_off: u32,
) -> Vec<(u32, u32)> {
    let Some(hdr) = image.read_rva(rsrc_base.saturating_add(rel_off), 16) else {
        return Vec::new();
    };
    let named = usize::from(u16_at(&hdr, 12).unwrap_or(0));
    let id_count = usize::from(u16_at(&hdr, 14).unwrap_or(0));
    let total = named.saturating_add(id_count).min(MAX_RSRC_ENTRIES);
    if total == 0 {
        return Vec::new();
    }
    let Some(buf) = image.read_rva(
        rsrc_base.saturating_add(rel_off).saturating_add(16),
        total * 8,
    ) else {
        return Vec::new();
    };
    buf.as_chunks::<8>()
        .0
        .iter()
        .filter_map(|e| Some((u32_at(e, 0)?, u32_at(e, 4)?)))
        .collect()
}

fn parse_version<S: Source>(src: S) -> Option<PeFileVersion> {
    let ParsedHeaders {
        rsrc_dir: Some((rsrc_rva, _)),
        mut image,
        ..
    } = parse_headers(src).ok()?
    else {
        return None;
    };
    // Level 1: resource type directory -> find RT_VERSION (16).
    let type_entries = read_rsrc_entries(&mut image, rsrc_rva, 0);
    let (_, type_off) = type_entries
        .into_iter()
        .find(|&(id, off)| id == RT_VERSION && (off & 0x8000_0000) != 0)?;

    // Level 2: version resource name/ID directory -> first subdirectory.
    let name_entries = read_rsrc_entries(&mut image, rsrc_rva, type_off & 0x7fff_ffff);
    for (_, name_off) in name_entries {
        if (name_off & 0x8000_0000) == 0 {
            continue;
        }
        // Level 3: language directory -> first data entry.
        let lang_entries = read_rsrc_entries(&mut image, rsrc_rva, name_off & 0x7fff_ffff);
        for (_, data_off) in lang_entries {
            if (data_off & 0x8000_0000) != 0 {
                continue;
            }
            let Some(data_entry) = image.read_rva(rsrc_rva.saturating_add(data_off), 16) else {
                continue;
            };
            let data_rva = u32_at(&data_entry, 0)?;
            let data_size = (u32_at(&data_entry, 4)? as usize).min(MAX_VERSION_RSRC_BYTES);
            if data_size < 52 {
                continue;
            }
            let Some(payload) = image.read_rva(data_rva, data_size) else {
                continue;
            };
            if let Some(ver) = extract_fixed_file_info(&payload) {
                return Some(ver);
            }
        }
    }
    None
}

fn extract_fixed_file_info(payload: &[u8]) -> Option<PeFileVersion> {
    let mut i = 0usize;
    while i.saturating_add(52) <= payload.len() {
        if u32_at(payload, i) == Some(VS_FIXEDFILEINFO_SIG) {
            let ms = u32_at(payload, i + 8)?;
            let ls = u32_at(payload, i + 12)?;
            return Some(PeFileVersion {
                major: (ms >> 16) as u16,
                minor: (ms & 0xffff) as u16,
                build: (ls >> 16) as u16,
                revision: (ls & 0xffff) as u16,
            });
        }
        i += 4;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal PE file built in the test: one `.idata` section holding the
    /// import descriptors, the delay-load descriptors and the DLL names.
    pub(crate) fn build_pe(machine: u16, imports: &[&str], delayed: &[&str]) -> Vec<u8> {
        build_pe_ex(machine, false, imports, delayed, None, &[])
    }

    /// Extended synthetic PE builder supporting `IMAGE_FILE_DLL`, a minimal
    /// `RT_VERSION` (`VS_FIXEDFILEINFO`) resource tree, and named exports.
    pub(crate) fn build_pe_ex(
        machine: u16,
        is_dll: bool,
        imports: &[&str],
        delayed: &[&str],
        version: Option<(u16, u16, u16, u16)>,
        exports: &[&str],
    ) -> Vec<u8> {
        let pe32_plus = machine != 0x014c;
        let optional_size: usize = if pe32_plus { 240 } else { 224 };
        let pe_at = 0x80usize;
        let headers_end = pe_at + 24 + optional_size + 40;
        let raw_offset = headers_end.next_multiple_of(0x200);
        let section_rva = 0x1000u32;

        // Section layout: imports, delay imports, import names, exports, rsrc.
        let desc_size = (imports.len() + 1) * 20;
        let delay_size = (delayed.len() + 1) * 32;
        let names_at = desc_size + delay_size;
        let mut section = vec![0u8; names_at];
        let mut names = Vec::new();
        let mut name_rvas = Vec::new();
        for name in imports.iter().chain(delayed) {
            name_rvas.push(section_rva + (names_at + names.len()) as u32);
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        for (i, rva) in name_rvas.iter().take(imports.len()).enumerate() {
            section[i * 20 + 12..i * 20 + 16].copy_from_slice(&rva.to_le_bytes());
        }
        for (i, rva) in name_rvas.iter().skip(imports.len()).enumerate() {
            let at = desc_size + i * 32;
            section[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
            section[at + 4..at + 8].copy_from_slice(&rva.to_le_bytes());
        }
        section.extend_from_slice(&names);

        // Optional Export Directory (Data Directory 0).
        let mut export_dir_entry: Option<(u32, u32)> = None;
        if !exports.is_empty() {
            while !section.len().is_multiple_of(4) {
                section.push(0);
            }
            let exp_off = section.len();
            let exp_rva = section_rva + exp_off as u32;
            let names_tbl_off = exp_off + 40;
            let names_tbl_rva = section_rva + names_tbl_off as u32;
            section.resize(names_tbl_off + exports.len() * 4, 0);
            let mut exp_name_rvas = Vec::with_capacity(exports.len());
            for &sym in exports {
                exp_name_rvas.push(section_rva + section.len() as u32);
                section.extend_from_slice(sym.as_bytes());
                section.push(0);
            }
            section[exp_off + 24..exp_off + 28]
                .copy_from_slice(&(exports.len() as u32).to_le_bytes());
            section[exp_off + 32..exp_off + 36].copy_from_slice(&names_tbl_rva.to_le_bytes());
            for (i, rva) in exp_name_rvas.into_iter().enumerate() {
                let at = names_tbl_off + i * 4;
                section[at..at + 4].copy_from_slice(&rva.to_le_bytes());
            }
            export_dir_entry = Some((exp_rva, (section.len() - exp_off) as u32));
        }

        // Optional Resource Directory (Data Directory 2) with RT_VERSION.
        let mut rsrc_dir_entry: Option<(u32, u32)> = None;
        if let Some((maj, min, bld, rev)) = version {
            while !section.len().is_multiple_of(4) {
                section.push(0);
            }
            let rsrc_off = section.len();
            let rsrc_rva = section_rva + rsrc_off as u32;
            // Level 1 (24B) + Level 2 (24B) + Level 3 (24B) + DataEntry (16B) + Payload (68B)
            let mut rsrc = vec![0u8; 24 + 24 + 24 + 16 + 68];
            // Level 1 at 0: 1 ID entry -> RT_VERSION (16), subdir at 24
            rsrc[14..16].copy_from_slice(&1u16.to_le_bytes());
            rsrc[16..20].copy_from_slice(&RT_VERSION.to_le_bytes());
            rsrc[20..24].copy_from_slice(&(0x8000_0000u32 | 24).to_le_bytes());
            // Level 2 at 24: 1 ID entry -> ID 1, subdir at 48
            rsrc[24 + 14..24 + 16].copy_from_slice(&1u16.to_le_bytes());
            rsrc[24 + 16..24 + 20].copy_from_slice(&1u32.to_le_bytes());
            rsrc[24 + 20..24 + 24].copy_from_slice(&(0x8000_0000u32 | 48).to_le_bytes());
            // Level 3 at 48: 1 ID entry -> lang 0x0409, data entry at 72
            rsrc[48 + 14..48 + 16].copy_from_slice(&1u16.to_le_bytes());
            rsrc[48 + 16..48 + 20].copy_from_slice(&0x0409u32.to_le_bytes());
            rsrc[48 + 20..48 + 24].copy_from_slice(&72u32.to_le_bytes());
            // Data entry at 72 -> payload at 88, size 68
            let payload_rva = rsrc_rva + 88;
            rsrc[72..76].copy_from_slice(&payload_rva.to_le_bytes());
            rsrc[76..80].copy_from_slice(&68u32.to_le_bytes());
            // Payload at 88: 16B header padding + 52B VS_FIXEDFILEINFO at offset 104
            let ffi = 88 + 16;
            rsrc[ffi..ffi + 4].copy_from_slice(&VS_FIXEDFILEINFO_SIG.to_le_bytes());
            let ms = (u32::from(maj) << 16) | u32::from(min);
            let ls = (u32::from(bld) << 16) | u32::from(rev);
            rsrc[ffi + 8..ffi + 12].copy_from_slice(&ms.to_le_bytes());
            rsrc[ffi + 12..ffi + 16].copy_from_slice(&ls.to_le_bytes());
            section.extend_from_slice(&rsrc);
            rsrc_dir_entry = Some((rsrc_rva, rsrc.len() as u32));
        }

        let raw_size = section.len().next_multiple_of(0x200);
        section.resize(raw_size, 0);

        let mut out = vec![0u8; raw_offset];
        out[..2].copy_from_slice(b"MZ");
        out[0x3c..0x40].copy_from_slice(&(pe_at as u32).to_le_bytes());
        out[pe_at..pe_at + 4].copy_from_slice(b"PE\0\0");
        out[pe_at + 4..pe_at + 6].copy_from_slice(&machine.to_le_bytes());
        out[pe_at + 6..pe_at + 8].copy_from_slice(&1u16.to_le_bytes());
        out[pe_at + 20..pe_at + 22].copy_from_slice(&(optional_size as u16).to_le_bytes());
        let chars: u16 = if is_dll { 0x2022 } else { 0x0022 };
        out[pe_at + 22..pe_at + 24].copy_from_slice(&chars.to_le_bytes());
        let opt = pe_at + 24;
        let magic: u16 = if pe32_plus { 0x20b } else { 0x10b };
        out[opt..opt + 2].copy_from_slice(&magic.to_le_bytes());
        let (count_at, dirs_at) = if pe32_plus { (108, 112) } else { (92, 96) };
        out[opt + count_at..opt + count_at + 4].copy_from_slice(&16u32.to_le_bytes());
        let dir = |out: &mut Vec<u8>, index: usize, rva: u32, size: u32| {
            let at = opt + dirs_at + index * 8;
            out[at..at + 4].copy_from_slice(&rva.to_le_bytes());
            out[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
        };
        if let Some((rva, size)) = export_dir_entry {
            dir(&mut out, 0, rva, size);
        }
        if !imports.is_empty() {
            dir(&mut out, 1, section_rva, desc_size as u32);
        }
        if let Some((rva, size)) = rsrc_dir_entry {
            dir(&mut out, 2, rva, size);
        }
        if !delayed.is_empty() {
            dir(
                &mut out,
                13,
                section_rva + desc_size as u32,
                delay_size as u32,
            );
        }
        let sec = opt + optional_size;
        out[sec..sec + 6].copy_from_slice(b".idata");
        out[sec + 8..sec + 12].copy_from_slice(&(raw_size as u32).to_le_bytes());
        out[sec + 12..sec + 16].copy_from_slice(&section_rva.to_le_bytes());
        out[sec + 16..sec + 20].copy_from_slice(&(raw_size as u32).to_le_bytes());
        out[sec + 20..sec + 24].copy_from_slice(&(raw_offset as u32).to_le_bytes());
        out.extend_from_slice(&section);
        out
    }

    #[test]
    fn reads_dll_flag_version_and_named_exports() {
        let dll = build_pe_ex(
            0x8664,
            true,
            &["kernel32.dll"],
            &[],
            Some((310, 2, 1, 0)),
            &["NVSDK_NGX_D3D12_Init"],
        );
        let info = read_bytes(&dll).unwrap();
        assert_eq!(info.machine, Machine::X64);
        assert!(info.is_dll);
        let ver = read_file_version_bytes(&dll).unwrap();
        assert_eq!(ver.to_string(), "310.2.1.0");
        assert_eq!(
            has_named_exports_bytes(&dll, &["nvsdk_ngx_d3d12_init", "Missing"]),
            ["nvsdk_ngx_d3d12_init"]
        );

        let exe = build_pe_ex(
            0x8664,
            false,
            &["d3d12.dll"],
            &[],
            None,
            &["D3D12SDKVersion", "D3D12SDKPath"],
        );
        assert!(!read_bytes(&exe).unwrap().is_dll);
        assert!(read_file_version_bytes(&exe).is_none());
        assert_eq!(
            has_named_exports_bytes(&exe, &["D3D12SDKVersion", "D3D12SDKPath"]),
            ["D3D12SDKVersion", "D3D12SDKPath"]
        );
    }

    #[test]
    fn reads_machine_and_imports_of_64_bit_programs() {
        let pe = build_pe(
            0x8664,
            &["KERNEL32.dll", "d3d11.dll", "DXGI.dll"],
            &["XInput1_4.dll"],
        );
        let info = read_bytes(&pe).unwrap();
        assert_eq!(info.machine, Machine::X64);
        assert_eq!(
            info.imports,
            ["kernel32.dll", "d3d11.dll", "dxgi.dll", "xinput1_4.dll"]
        );
    }

    #[test]
    fn reads_32_bit_programs() {
        let pe = build_pe(0x014c, &["d3d9.dll", "USER32.dll"], &[]);
        let info = read_bytes(&pe).unwrap();
        assert_eq!(info.machine, Machine::X86);
        assert_eq!(info.imports, ["d3d9.dll", "user32.dll"]);
    }

    #[test]
    fn reads_files_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Game.exe");
        std::fs::write(&path, build_pe(0x8664, &["opengl32.dll"], &[])).unwrap();
        assert_eq!(read_file(&path).unwrap().imports, ["opengl32.dll"]);
    }

    #[test]
    fn refuses_what_is_not_a_program() {
        assert!(read_bytes(b"").is_err());
        assert!(read_bytes(b"#!/bin/sh\necho hi\n").is_err());
        let mut pe = build_pe(0x8664, &["d3d9.dll"], &[]);
        pe.truncate(0x90);
        assert!(read_bytes(&pe).is_err());
    }

    #[test]
    fn survives_broken_tables() {
        // Import directory pointing outside every section: no imports, no panic.
        let mut pe = build_pe(0x8664, &["d3d9.dll"], &[]);
        let opt = 0x80 + 24;
        pe[opt + 112 + 8..opt + 112 + 12].copy_from_slice(&0x7fff_0000u32.to_le_bytes());
        let info = read_bytes(&pe).unwrap();
        assert!(info.imports.is_empty());
    }
}
