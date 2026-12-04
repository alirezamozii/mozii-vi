//! Offline PE signature scanner and RDNA2 tile-XOR solver (`darner-probe`).
//!
//! Runs locally on the user's machine outside the repository against a title
//! binary or synthetic tile samples. Zero game bytes or symbols are embedded
//! here: patterns are supplied via CLI or local signature files and written to
//! a local `darner-offsets.toml` outside git.

mod xor_probe;

use std::fs;
use std::path::{Path, PathBuf};

/// One PE32/PE32+ section header parsed from disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeSection {
    pub name: String,
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub raw_size: u32,
    pub raw_offset: u32,
    pub characteristics: u32,
}

impl PeSection {
    /// `IMAGE_SCN_MEM_EXECUTE` (0x2000_0000).
    pub fn is_executable(&self) -> bool {
        self.characteristics & 0x2000_0000 != 0
    }
}

/// Parsed masked byte pattern (`None` = `??` wildcard).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskedPattern {
    pub name: String,
    pub bytes: Vec<Option<u8>>,
}

/// One resolved RVA hit produced by scanning a PE image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OffsetHit {
    pub name: String,
    pub section: String,
    pub rva: u64,
    pub file_offset: usize,
}

fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    let slice: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let slice: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

/// Parses PE32+ section headers without external crates.
pub fn parse_pe_sections(data: &[u8]) -> Result<Vec<PeSection>, String> {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return Err("not a PE image (missing MZ header)".to_owned());
    }
    let pe_off = read_u32_le(data, 0x3C).ok_or("truncated e_lfanew")? as usize;
    if data.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return Err("missing PE\\0\\0 signature".to_owned());
    }
    let coff_off = pe_off + 4;
    let num_sections = read_u16_le(data, coff_off + 2).ok_or("truncated COFF header")? as usize;
    let opt_size = read_u16_le(data, coff_off + 16).ok_or("truncated COFF optional size")? as usize;
    let table_off = coff_off + 20 + opt_size;
    let mut out = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let base = table_off + i * 40;
        let hdr = data
            .get(base..base + 40)
            .ok_or_else(|| format!("section header {i} extends past EOF"))?;
        let raw_name = &hdr[0..8];
        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&raw_name[..end]).into_owned();
        out.push(PeSection {
            name,
            virtual_size: read_u32_le(hdr, 8).unwrap_or(0),
            virtual_address: read_u32_le(hdr, 12).unwrap_or(0),
            raw_size: read_u32_le(hdr, 16).unwrap_or(0),
            raw_offset: read_u32_le(hdr, 20).unwrap_or(0),
            characteristics: read_u32_le(hdr, 36).unwrap_or(0),
        });
    }
    Ok(out)
}

/// Parses a whitespace-separated hex signature like `"48 8B ?? ?? 89 44 24"`.
pub fn parse_pattern(name: impl Into<String>, spec: &str) -> Result<MaskedPattern, String> {
    let mut bytes = Vec::new();
    for tok in spec.split_whitespace() {
        if tok == "?" || tok == "??" {
            bytes.push(None);
        } else {
            let b = u8::from_str_radix(tok, 16)
                .map_err(|_| format!("invalid hex token `{tok}` in pattern"))?;
            bytes.push(Some(b));
        }
    }
    if bytes.is_empty() || bytes.iter().all(Option::is_none) {
        return Err("pattern must contain at least one concrete byte".to_owned());
    }
    Ok(MaskedPattern {
        name: name.into(),
        bytes,
    })
}

/// Scans executable sections of `data` for all occurrences of `patterns`.
pub fn scan_executable_sections(
    data: &[u8],
    sections: &[PeSection],
    patterns: &[MaskedPattern],
) -> Vec<OffsetHit> {
    let mut hits = Vec::new();
    for sec in sections.iter().filter(|s| s.is_executable()) {
        let start = sec.raw_offset as usize;
        let end = start.saturating_add(sec.raw_size as usize).min(data.len());
        if start >= end {
            continue;
        }
        let slice = &data[start..end];
        for pat in patterns {
            let plen = pat.bytes.len();
            if plen > slice.len() {
                continue;
            }
            for pos in 0..=slice.len() - plen {
                let matched = pat
                    .bytes
                    .iter()
                    .enumerate()
                    .all(|(i, want)| want.is_none_or(|b| slice[pos + i] == b));
                if matched {
                    hits.push(OffsetHit {
                        name: pat.name.clone(),
                        section: sec.name.clone(),
                        rva: u64::from(sec.virtual_address) + pos as u64,
                        file_offset: start + pos,
                    });
                }
            }
        }
    }
    hits
}

/// Formats discovered RVAs as a local `darner-offsets.toml` file.
pub fn format_offsets_toml(image_name: &str, hits: &[OffsetHit]) -> String {
    let mut out = String::new();
    out.push_str("# Generated locally by darner-probe. Keep outside the repository.\n");
    out.push_str(&format!("image = \"{image_name}\"\n\n"));
    out.push_str("[offsets]\n");
    for h in hits {
        out.push_str(&format!(
            "{} = \"0x{:x}\" # section={} file_offset=0x{:x}\n",
            h.name, h.rva, h.section, h.file_offset
        ));
    }
    out
}

fn load_patterns_file(path: &Path) -> Result<Vec<MaskedPattern>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (name, spec) = trimmed
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected `name = HH ?? HH`", idx + 1))?;
        out.push(parse_pattern(name.trim(), spec.trim())?);
    }
    Ok(out)
}

fn print_usage() {
    println!("darner-probe: offline PE signature scanner and RDNA2 SW_64KB_*_X XOR solver");
    println!();
    println!("Commands:");
    println!("  darner-probe scan <exe> [--patterns <file>] [--out <darner-offsets.toml>]");
    println!("  darner-probe xor-probe <samples.csv>");
    println!("      samples.csv lines: x,y,offset (decimal or 0x hex)");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_usage();
        return;
    }
    match args[0].as_str() {
        "scan" => {
            if args.len() < 2 {
                eprintln!("error: missing <exe> path");
                std::process::exit(2);
            }
            let exe = PathBuf::from(&args[1]);
            let mut pat_file: Option<PathBuf> = None;
            let mut out_file: Option<PathBuf> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--patterns" if i + 1 < args.len() => {
                        pat_file = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--out" if i + 1 < args.len() => {
                        out_file = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("error: unknown argument `{other}`");
                        std::process::exit(2);
                    }
                }
            }
            let data = match fs::read(&exe) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("error: failed reading {}: {e}", exe.display());
                    std::process::exit(1);
                }
            };
            let sections = match parse_pe_sections(&data) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            };
            let patterns = match pat_file {
                Some(p) => match load_patterns_file(&p) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                },
                None => Vec::new(),
            };
            let hits = scan_executable_sections(&data, &sections, &patterns);
            let name = exe
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown.exe");
            let toml = format_offsets_toml(name, &hits);
            if let Some(out_path) = out_file {
                if let Err(e) = fs::write(&out_path, &toml) {
                    eprintln!("error: failed writing {}: {e}", out_path.display());
                    std::process::exit(1);
                }
                println!(
                    "wrote {} ({} sections parsed, {} hits)",
                    out_path.display(),
                    sections.len(),
                    hits.len()
                );
            } else {
                println!(
                    "# parsed {} PE sections ({} executable), {} hits",
                    sections.len(),
                    sections.iter().filter(|s| s.is_executable()).count(),
                    hits.len()
                );
                print!("{toml}");
            }
        }
        "xor-probe" => {
            if args.len() < 2 {
                eprintln!("error: missing <samples.csv> path");
                std::process::exit(2);
            }
            let csv = match fs::read_to_string(&args[1]) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: reading {}: {e}", args[1]);
                    std::process::exit(1);
                }
            };
            let samples = match xor_probe::parse_samples_csv(&csv) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            };
            match xor_probe::solve_tile_xor(&samples) {
                Ok(mat) => {
                    println!(
                        "solved exact 16-bit SW_64KB XOR matrix from {} samples:",
                        samples.len()
                    );
                    print!("{}", mat.format_table());
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("error: unknown command `{other}`");
            print_usage();
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pe(text_bytes: &[u8]) -> Vec<u8> {
        let mut img = vec![0u8; 0x400 + text_bytes.len()];
        img[0] = b'M';
        img[1] = b'Z';
        // e_lfanew = 0x80
        img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        img[0x80..0x84].copy_from_slice(b"PE\0\0");
        // NumberOfSections = 1, SizeOfOptionalHeader = 0x10
        img[0x84 + 2..0x84 + 4].copy_from_slice(&1u16.to_le_bytes());
        img[0x84 + 16..0x84 + 18].copy_from_slice(&0x10u16.to_le_bytes());
        // Section header at 0x84 + 20 + 0x10 = 0xA8
        let sh = 0xA8;
        img[sh..sh + 5].copy_from_slice(b".text");
        img[sh + 8..sh + 12].copy_from_slice(&(text_bytes.len() as u32).to_le_bytes());
        img[sh + 12..sh + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        img[sh + 16..sh + 20].copy_from_slice(&(text_bytes.len() as u32).to_le_bytes());
        img[sh + 20..sh + 24].copy_from_slice(&0x400u32.to_le_bytes());
        img[sh + 36..sh + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes()); // RX code
        img[0x400..0x400 + text_bytes.len()].copy_from_slice(text_bytes);
        img
    }

    #[test]
    fn parses_pe_and_scans_masked_pattern_into_toml() {
        let code = [0x90, 0x48, 0x8B, 0x05, 0x12, 0x34, 0x89, 0x44, 0x24, 0xC3];
        let pe = synthetic_pe(&code);
        let sections = parse_pe_sections(&pe).unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].name, ".text");
        assert!(sections[0].is_executable());

        let pat = parse_pattern("camera_cbv_write", "48 8B ?? ?? 34 89").unwrap();
        let hits = scan_executable_sections(&pe, &sections, &[pat]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rva, 0x1001);
        assert_eq!(hits[0].file_offset, 0x401);

        let toml = format_offsets_toml("synthetic.exe", &hits);
        assert!(toml.contains("camera_cbv_write = \"0x1001\""));
    }

    #[test]
    fn rejects_invalid_pe_and_all_wildcard_patterns() {
        assert!(parse_pe_sections(b"not a pe").is_err());
        assert!(parse_pattern("bad", "?? ??").is_err());
        assert!(parse_pattern("bad_hex", "ZZ 11").is_err());
    }
}
